#pragma once
// All sessions are owned by the presenter thread and its single D3D11 device.
// No shared handles, external device creation or cross-adapter copy.
#include <array>
#include <memory>
#include <fstream>
#include <filesystem>
#include <climits>
#pragma comment(lib,"mfplat.lib")
#pragma comment(lib,"mfreadwrite.lib")
#pragma comment(lib,"mfuuid.lib")
#pragma comment(lib,"ole32.lib")
#pragma comment(lib,"dxguid.lib")
#include "../native-media-ingest/native_session.hpp"
#include "../native-media-ingest/plane_bridge.hpp"
class MediaReadLock{
 HANDLE h=INVALID_HANDLE_VALUE;
public:
 explicit MediaReadLock(const std::wstring& path){
  h=CreateFileW(path.c_str(),GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,FILE_ATTRIBUTE_NORMAL,nullptr);
  require(h!=INVALID_HANDLE_VALUE,"native owner requires protected local file");
 }
 ~MediaReadLock(){if(h!=INVALID_HANDLE_VALUE)CloseHandle(h);}
 MediaReadLock(const MediaReadLock&)=delete;MediaReadLock& operator=(const MediaReadLock&)=delete;
};
struct NativeBudgetUnavailable{};
class OwnershipBudget{
 uint64_t limit,base,used;
 std::array<uint64_t,2> amounts{};
public:
 OwnershipBudget(uint64_t max,uint64_t fixed):limit(max),base(fixed),used(fixed){require(fixed<=max,"owner fixed budget");}
 void set(UINT id,uint64_t bytes){
  require(id<amounts.size()&&used>=amounts[id],"owner budget slot");
  uint64_t other=used-amounts[id];if(bytes>limit-other)throw NativeBudgetUnavailable{};
  used=other+bytes;amounts[id]=bytes;
 }
 uint64_t total()const{return used;}
 uint64_t fixed()const{return base;}
 static uint64_t source_bytes(const D3D11_TEXTURE2D_DESC& d,UINT w,UINT h){
  require(d.Width<=4096&&d.Height<=2304&&d.ArraySize>=1&&d.ArraySize<=64&&(d.Format==DXGI_FORMAT_NV12||d.Format==DXGI_FORMAT_P010),"native allocation shape");
  uint64_t planar=uint64_t(d.Width)*d.Height*3u/(d.Format==DXGI_FORMAT_P010?1u:2u);
  return planar*(uint64_t(d.ArraySize)+1)+uint64_t(std::min(w,512u))*std::min(h,512u)*16+176;
 }
};
class UnifiedGpuOwner {
 // COM/MF lifetime must enclose all source readers and their textures.
 struct Runtime{
  bool com=false,mf=false;
  Runtime(){ck(CoInitializeEx(nullptr,COINIT_MULTITHREADED),"native owner COM");com=true;
   HRESULT hr=MFStartup(MF_VERSION,MFSTARTUP_FULL);if(FAILED(hr)){CoUninitialize();com=false;ck(hr,"native owner MF");}mf=true;}
  ~Runtime(){if(mf)MFShutdown();if(com)CoUninitialize();}
 } runtime;
 ComPtr<ID3D11Device> dev;ComPtr<ID3D11DeviceContext> ctx;
 ComPtr<IMFDXGIDeviceManager> manager;
 ComPtr<IDXGIAdapter3> adapter;bool hardware=true;
 UINT w,h,slots;
 OwnershipBudget budget;
 struct Source{
  MediaReadLock mediaLock,planLock;
  Plan plan;
  NativeSourceSession reader;
  PlaneBridge bridge;
  size_t next=0;bool pinned=false;uint64_t reservation=0,poolBytes=0,editorialId=0;UINT stagedOrdinal=UINT_MAX;LONGLONG stagedPts=0;
  std::vector<ComPtr<IUnknown>> poolIdentities;
  Source(ID3D11Device* d,ID3D11DeviceContext* c,IMFDXGIDeviceManager* m,const std::wstring& path,const std::wstring& planPath,bool ten,UINT width,UINT height):
   mediaLock(path),planLock(planPath),plan(read_plan(planPath.c_str())),
   reader(d,m,path,ten,&plan),bridge(d,c,reader.w,reader.h,ten,plan.signal,plan.full!=0){
    require(plan.reference.empty()&&reader.w==width&&reader.h==height,"unified input 1 requires same-sized source and non-reference plan");
   }
 };
 std::array<std::unique_ptr<Source>,2> sources;
 uint64_t opened=0,prefetchIssued=0,prefetchHits=0,prefetchDiscarded=0;
 bool prefetchEnabled=true;
 struct Memory{uint64_t usage=UINT64_MAX,budget=UINT64_MAX;};
 Memory memory(){
  DXGI_QUERY_VIDEO_MEMORY_INFO info{};
  if(hardware&&adapter&&SUCCEEDED(adapter->QueryVideoMemoryInfo(0,DXGI_MEMORY_SEGMENT_GROUP_LOCAL,&info)))return {info.CurrentUsage,info.Budget};
  return {};
 }
 static bool admits(uint64_t usage,uint64_t available,uint64_t reserve){
  // Keep 10% of the reported process budget free, avoid overflow.
  uint64_t ceiling=available-available/10;return usage<=ceiling&&reserve<=ceiling-usage;
 }
 void pressure(uint64_t reserve=0){
  ck(dev->GetDeviceRemovedReason(),"unified device status");
  auto m=memory();if(m.budget!=UINT64_MAX&&(m.budget==0||!admits(m.usage,m.budget,reserve)))throw NativeBudgetUnavailable{};
 }
 void account(UINT id,Source& s,const NativeSourceSession::Frame& frame){
  // Account unique observed decoder allocation identities, not just the last
  // frame. Retain texture identities (not IMFSample) until source close.
  ComPtr<IUnknown> allocation;ck(frame.texture.As(&allocation),"decoder pool identity");
  bool found=false;for(const auto& identity:s.poolIdentities)if(identity.Get()==allocation.Get())found=true;
  const auto& d=frame.desc;
  uint64_t one=uint64_t(d.Width)*d.Height*3/(d.Format==DXGI_FORMAT_P010?1u:2u);
  const uint64_t pool=one*d.ArraySize;
  require(d.Width%2==0&&d.Height%2==0,"native padded allocation alignment");
  uint64_t logical=OwnershipBudget::source_bytes(d,w,h)-pool+s.poolBytes+(found?0:pool)+(s.plan.indexed?one:0);
  require(found||s.poolIdentities.size()<64,"native observed pool identity limit");
  budget.set(id,std::max(s.reservation,logical));
  if(!found){s.poolIdentities.push_back(allocation);s.poolBytes+=pool;}
  pressure();
 }
public:
 UnifiedGpuOwner(ID3D11Device* d,ID3D11DeviceContext* c,UINT width,UINT height,UINT slotCount):
 dev(d),ctx(c),w(width),h(height),slots(slotCount),
 budget(768ull*1024*1024,uint64_t(width)*height*4*(slotCount+2)+uint64_t(std::min(width,512u))*std::min(height,512u)*32+48){
  require(d&&c&&slots&&slots<=16,"owner device/slots");
  ComPtr<ID3D11Device> contextDevice;c->GetDevice(&contextDevice);ComPtr<IUnknown> a,b;ck(dev.As(&a),"owner identity");ck(contextDevice.As(&b),"context identity");require(a.Get()==b.Get(),"foreign context");
  ComPtr<ID3D10Multithread> mt;ck(ctx.As(&mt),"owner multithread");mt->SetMultithreadProtected(TRUE);
  UINT token=0;ck(MFCreateDXGIDeviceManager(&token,&manager),"unified DXGI manager");ck(manager->ResetDevice(dev.Get(),token),"unified reset device");
  ComPtr<IDXGIDevice> dx;ck(dev.As(&dx),"owner DXGI device");ComPtr<IDXGIAdapter> ad;ck(dx->GetAdapter(&ad),"owner adapter");(void)ad.As(&adapter);
  ComPtr<IDXGIAdapter1> ad1;ck(ad.As(&ad1),"owner adapter1");DXGI_ADAPTER_DESC1 desc{};ck(ad1->GetDesc1(&desc),"owner adapter descriptor");hardware=(desc.Flags&DXGI_ADAPTER_FLAG_SOFTWARE)==0;
  ck(dev->GetDeviceRemovedReason(),"unified initial device status");
 }
 void open(UINT id,bool ten,const std::wstring& path,const std::wstring& planPath){
  require(id<sources.size()&&!sources[id],"native source slot occupied");
  if(!hardware)throw CapabilityUnavailable{"software adapter has no native video admission"};
  // Reserve a conservative working allocation before constructing reader/bridge;
  // decoder/driver allocation is external and measured after the first sample.
  uint64_t reserve=uint64_t(w)*h*(ten?3u:2u)*18+4ull*1024*1024;
  pressure(reserve);budget.set(id,reserve);
  try{sources[id]=std::make_unique<Source>(dev.Get(),ctx.Get(),manager.Get(),local_mp4(path.c_str()),planPath,ten,w,h);sources[id]->reservation=reserve;pressure();++opened;}
  catch(...){sources[id].reset();budget.set(id,0);throw;}
 }
 struct Receipt{LONGLONG pts;std::array<UINT,8> audit;uint64_t logicalBytes;uint64_t opens;};
 Receipt prepare(UINT id,UINT step,UINT slot,uint64_t editorial,ResidentGpu& resident){
  require(id<sources.size()&&sources[id]&&slot<slots,"unified source/output absent");
  auto& s=*sources[id];require(!s.plan.indexed&&step==s.next&&step<s.plan.frames.size(),"native request step mismatch");
  pressure();
  auto frame=s.reader.read(&s.plan.frames[step]);
  require(bool(frame.sample),"native frame absent");
  account(id,s,frame);s.bridge.stage(frame.texture.Get(),frame.sub);
  // sample remains live until the resident fence and audit complete.
  auto audit=s.bridge.compose_staged(resident,slot,editorial);
  pressure();++s.next;return {frame.pts,audit,budget.total(),opened};
 }
 Receipt advance(UINT id,UINT ordinal,uint64_t editorial){
  require(id<sources.size()&&sources[id],"timeline source missing");auto& s=*sources[id];
  require(s.plan.indexed&&ordinal<s.plan.frames.size(),"timeline ordinal outside plan");
  pressure();
  if(s.stagedOrdinal!=ordinal){
   UINT start=s.stagedOrdinal==UINT_MAX?0:s.stagedOrdinal+1;bool seek=false;
   if(s.stagedOrdinal!=UINT_MAX&&(ordinal<s.stagedOrdinal||ordinal-s.stagedOrdinal>120)||s.stagedOrdinal==UINT_MAX&&ordinal>120){
    start=ordinal;while(start>0&&!s.plan.frames[start].seek)--start;seek=true;
   }
   require(start<=ordinal&&ordinal-start<600,"timeline decode window exceeds budget");
   if(seek&&s.reader.pending()){auto q=s.plan.frames.at(size_t(s.stagedOrdinal)+1);q.seek=false;auto stale=s.reader.read(&q);require(bool(stale.sample),"prefetch drain sample");++prefetchDiscarded;}
   for(UINT i=start;i<=ordinal;++i){
    Request request=s.plan.frames[i];request.seek=seek&&i==start;
    bool prefetched=s.reader.pending();auto frame=s.reader.read(&request);require(bool(frame.sample),"timeline native frame absent");if(prefetched)++prefetchHits;account(id,s,frame);
    if(i==ordinal){s.bridge.stage(frame.texture.Get(),frame.sub);s.stagedPts=frame.pts;s.stagedOrdinal=ordinal;}
   }
  }
  s.editorialId=editorial;pressure();
  if(prefetchEnabled&&!s.reader.pending()&&size_t(ordinal)+1<s.plan.frames.size()){
   auto m=memory();uint64_t reserve=uint64_t(w)*h*(s.reader.dxformat==DXGI_FORMAT_P010?3u:2u);
   if(m.budget!=UINT64_MAX&&admits(m.usage,m.budget,reserve)){s.reader.prefetch();++prefetchIssued;}
  }
  s.pinned=true;return {s.stagedPts,s.bridge.lastAudit,budget.total(),opened};
 }
 void layer(UINT id,UINT ordinal,uint64_t editorial,ResidentGpu& resident,UINT ox,UINT oy,UINT tw,UINT th,const PlaneBridge::Editorial& e){
  require(id<sources.size()&&sources[id],"timeline layer source missing");auto& s=*sources[id];
  require(s.plan.indexed&&s.stagedOrdinal==ordinal&&s.editorialId==editorial,"stale native layer identity");
  auto params=e;params.pad0=float(s.plan.chroma);s.bridge.layer(resident,ox,oy,tw,th,params);
 }
 void begin_frame(){for(auto& s:sources)if(s)s->pinned=false;}
 void release(UINT id){require(id<sources.size()&&sources[id]&&sources[id]->plan.indexed&&!sources[id]->pinned,"native release requires unpinned indexed source");close(id);}
 void discard_failed(UINT id){require(id<sources.size()&&sources[id]&&!sources[id]->pinned,"native failure after layer admission");close(id);}
 std::array<uint64_t,7> stats(){auto m=memory();return {budget.total(),m.usage,m.budget,opened,prefetchIssued,prefetchHits,prefetchDiscarded};}
 static bool test_admission(uint64_t usage,uint64_t limit,uint64_t reserve){return admits(usage,limit,reserve);}
 void close(UINT id){require(id<sources.size()&&sources[id],"native source absent");
  auto& s=*sources[id];if(s.reader.pending()){auto q=s.plan.frames.at(size_t(s.stagedOrdinal)+1);q.seek=false;auto stale=s.reader.read(&q);require(bool(stale.sample),"prefetch close sample");++prefetchDiscarded;}
  sources[id].reset();budget.set(id,0);
 }
 uint64_t used()const{return budget.total();}
};
static int owner_self_test(){
 require(UnifiedGpuOwner::test_admission(400,1000,500)&&!UnifiedGpuOwner::test_admission(400,1000,501)&&!UnifiedGpuOwner::test_admission(1001,1000,0),"owner pressure headroom");
 OwnershipBudget b(1000,100);b.set(0,500);b.set(1,400);require(b.total()==1000,"owner exact budget");
 bool denied=false;try{b.set(1,401);}catch(...){denied=true;}require(denied&&b.total()==1000,"owner overflow transaction");
 b.set(0,0);require(b.total()==500,"owner release");
 D3D11_TEXTURE2D_DESC d{};d.Width=3840;d.Height=2160;d.ArraySize=8;d.Format=DXGI_FORMAT_P010;
 require(OwnershipBudget::source_bytes(d,3840,2160)==uint64_t(3840)*2160*3*9+512ull*512*16+176,"owner padded pool accounting");
 ComPtr<ID3D11Device> dev;ComPtr<ID3D11DeviceContext> ctx;D3D_FEATURE_LEVEL level{};
 ck(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&dev,&level,&ctx),"owner WARP");
 UnifiedGpuOwner owner(dev.Get(),ctx.Get(),70,2,2);
 native_callback_self_test();
 require(owner.used()==uint64_t(70)*2*4*4+70ull*2*32+48,"owner fixed allocation");
 ComPtr<ID3D11Device> other;ComPtr<ID3D11DeviceContext> foreign;
 ck(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&other,&level,&foreign),"owner foreign WARP");
 denied=false;try{UnifiedGpuOwner invalid(dev.Get(),foreign.Get(),70,2,2);}catch(...){denied=true;}require(denied,"foreign device context accepted");
 std::printf("{\"unified_owner\":\"passed\",\"logical_budget\":\"passed\",\"foreign_context\":\"rejected\",\"async_callback\":\"passed\",\"scope\":\"WARP owner contract; no decoder\",\"physical\":\"NOT_MEASURED\"}\n");
 return 0;
}
