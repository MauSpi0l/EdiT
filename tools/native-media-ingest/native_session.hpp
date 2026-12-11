#pragma once
// Shared native media session: injected device + DXGI manager, never creates its own device.
#include <d3d11.h>
#include <d3d10.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <codecapi.h>
#include <filesystem>
#include <fstream>
#include <limits>
#include <cwctype>
#include <vector>
#include <string>
#include <memory>
#include <mutex>
#include <atomic>
#include <thread>
struct SeekFailure{};
struct CapabilityUnavailable{const char* stage;};
static std::wstring local_mp4(const wchar_t* arg){
 wchar_t full[32768]; DWORD n=GetFullPathNameW(arg,32768,full,nullptr);
 require(n>0&&n<32768,"invalid path");
 std::wstring p(full,n);
 if(p.rfind(L"\\\\?\\",0)==0)p.erase(0,4);
 require(p.size()>4&&iswalpha(p[0])&&p[1]==L':'&&p[2]==L'\\'&&p.find(L':',2)==std::wstring::npos,"local drive path required");
 wchar_t root[]={p[0],L':',L'\\',0}; auto drive=GetDriveTypeW(root);
 require(drive==DRIVE_FIXED||drive==DRIVE_REMOVABLE,"local disk required");
 auto attrs=GetFileAttributesW(p.c_str());
 require(attrs!=INVALID_FILE_ATTRIBUTES&&!(attrs&FILE_ATTRIBUTE_DIRECTORY)&&!(attrs&FILE_ATTRIBUTE_REPARSE_POINT),"ordinary local file required");
 auto ext=p.substr(p.size()-4);for(auto& c:ext)c=static_cast<wchar_t>(towlower(c));
 require(ext==L".mp4","R12 probe supports MP4 only");
 return p;
}
static bool valid_geometry(UINT32 w,UINT32 h){return w>=2&&h>=2&&w<=3840&&h<=2160&&w%2==0&&h%2==0;}
static bool valid_surface(const D3D11_TEXTURE2D_DESC& d,UINT32 w,UINT32 h,DXGI_FORMAT fmt,UINT sub){
 return valid_geometry(w,h)&&d.Format==fmt&&d.Width>=w&&d.Height>=h&&
 d.Width<=4096&&d.Height<=2304&&d.MipLevels==1&&d.ArraySize>0&&sub<d.ArraySize&&
 d.SampleDesc.Count==1&&d.Usage==D3D11_USAGE_DEFAULT&&d.CPUAccessFlags==0&&
 (d.BindFlags&D3D11_BIND_DECODER)!=0;
}
static UINT32 required_profile(bool hevc,bool ten,UINT32 profile){
 if(hevc)return profile==(ten?eAVEncH265VProfile_Main_420_10:eAVEncH265VProfile_Main_420_8);
 return !ten&&(profile==66||profile==77||profile==100);
}

struct Request{unsigned ordinal;bool seek;LONGLONG pts;};
struct Plan{unsigned signal=0,full=0;std::vector<Request> frames;std::wstring reference;bool indexed=false;unsigned chroma=0;};
static Plan read_plan(const wchar_t* path){
 std::ifstream f{std::filesystem::path(path)};std::string magic;
 Plan p;unsigned n=0;
 unsigned qualify=0;
 require(bool(f>>magic>>p.signal>>p.full>>n>>qualify)&&(magic=="R12P2"||magic=="R13I2")&&p.signal<=2&&p.full<=1&&n>=1,"invalid session plan");
 p.indexed=magic=="R13I2";require(n<=(p.indexed?216000u:600u)&&(p.indexed?(qualify==1||qualify==2):qualify<=1),"session plan budget");if(p.indexed)p.chroma=qualify;
 if(!p.indexed&&qualify){require(n<=8,"reference frame budget");p.reference=std::wstring(path)+L".yuv";}
 for(unsigned i=0;i<n;i++){unsigned ordinal=0,seek=0;LONGLONG pts=0;
  require(bool(f>>ordinal>>seek>>pts)&&seek<=1&&pts>=0&&ordinal<216000,"invalid frame request");
  if(p.indexed){require(ordinal==i&&(i==0?seek==1:pts>p.frames.back().pts&&pts-p.frames.back().pts>2),"invalid independent timeline index");}
  else require(i==0?(seek==0&&ordinal==0):(seek!=0||ordinal==p.frames.back().ordinal+1),"noncontiguous session plan");
  p.frames.push_back({ordinal,seek!=0,pts});
 }
 std::string extra;require(!(f>>extra),"extra session commands");return p;
}
static UINT32 attr(IMFAttributes* a,const GUID& k){UINT32 v=0;ck(a->GetUINT32(k,&v),"explicit media color attribute");return v;}
static void aperture(IMFMediaType* type,UINT w,UINT h){
 for(const GUID* key:{&MF_MT_MINIMUM_DISPLAY_APERTURE,&MF_MT_GEOMETRIC_APERTURE,&MF_MT_PAN_SCAN_APERTURE}){
  MFVideoArea area{};UINT32 n=0;
  HRESULT hr=type->GetBlob(*key,reinterpret_cast<UINT8*>(&area),sizeof(area),&n);
  if(hr==MF_E_ATTRIBUTENOTFOUND)continue;
  ck(hr,"video aperture");
  require(n==sizeof(area)&&area.OffsetX.value==0&&area.OffsetX.fract==0&&area.OffsetY.value==0&&area.OffsetY.fract==0&&area.Area.cx==LONG(w)&&area.Area.cy==LONG(h),"nontrivial video aperture");
 }
 UINT32 rot=0;if(SUCCEEDED(type->GetUINT32(MF_MT_VIDEO_ROTATION,&rot)))require(rot==0,"rotated video unsupported");
}
static void color_contract(IMFMediaType* native,IMFMediaType* output,const Plan& p,bool ten,UINT w,UINT h){
 UINT32 prim=p.signal==0?MFVideoPrimaries_BT709:MFVideoPrimaries_BT2020;
 UINT32 tr=p.signal==0?MFVideoTransFunc_709:(p.signal==1?MFVideoTransFunc_2084:MFVideoTransFunc_HLG);
 UINT32 mat=p.signal==0?MFVideoTransferMatrix_BT709:MFVideoTransferMatrix_BT2020_10;
 UINT32 range=p.full?MFNominalRange_0_255:MFNominalRange_16_235;
 require(p.signal==0||ten,"HDR requires P010");
 for(auto* t:{native,output}){
  require(attr(t,MF_MT_VIDEO_PRIMARIES)==prim&&attr(t,MF_MT_TRANSFER_FUNCTION)==tr&&attr(t,MF_MT_YUV_MATRIX)==mat&&attr(t,MF_MT_VIDEO_NOMINAL_RANGE)==range,"color tags differ from independent plan");
  aperture(t,w,h);
 }
 UINT32 chroma=attr(native,MF_MT_VIDEO_CHROMA_SITING);
 require(chroma!=0&&chroma==attr(output,MF_MT_VIDEO_CHROMA_SITING),"chroma siting missing or changed");
 if(p.indexed){UINT expected=p.chroma==2?MFVideoChromaSubsampling_MPEG2:MFVideoChromaSubsampling_MPEG1;require((chroma&~UINT(MFVideoChromaSubsampling_ProgressiveChroma))==expected,"chroma siting differs from independent timeline index");}
}
static bool pts_match(LONGLONG actual,LONGLONG expected){
 return actual==expected||(expected>0&&actual==expected-1)||(expected<(std::numeric_limits<LONGLONG>::max)()&&actual==expected+1);
}

// One outstanding read per Source Reader. The callback owns only its result,
// not the presenter or GPU context. All texture validation remains on the owner.
class NativeReadCallback final:public IMFSourceReaderCallback{
 std::atomic<ULONG> refs{1};std::mutex lock;HANDLE event=nullptr;
 bool armed=false,ready=false;HRESULT status=E_UNEXPECTED;
 DWORD stream=0,flags=0;LONGLONG pts=0;ComPtr<IMFSample> sample;
public:
 NativeReadCallback(){event=CreateEventW(nullptr,TRUE,FALSE,nullptr);require(event!=nullptr,"native async event");}
 ~NativeReadCallback(){CloseHandle(event);}
 STDMETHODIMP QueryInterface(REFIID iid,void** p)override{
  if(!p)return E_POINTER;*p=nullptr;if(iid!=IID_IUnknown&&iid!=__uuidof(IMFSourceReaderCallback))return E_NOINTERFACE;
  *p=static_cast<IMFSourceReaderCallback*>(this);AddRef();return S_OK;
 }
 STDMETHODIMP_(ULONG) AddRef()override{return ++refs;}
 STDMETHODIMP_(ULONG) Release()override{auto n=--refs;if(!n)delete this;return n;}
 STDMETHODIMP OnReadSample(HRESULT hr,DWORD st,DWORD fl,LONGLONG t,IMFSample* value)override{
  std::lock_guard<std::mutex> guard(lock);
  if(!armed||ready){status=E_UNEXPECTED;ready=true;SetEvent(event);return S_OK;}
  status=hr;stream=st;flags=fl;pts=t;sample=value;ready=true;SetEvent(event);return S_OK;
 }
 STDMETHODIMP OnEvent(DWORD,IMFMediaEvent*)override{return S_OK;}
 STDMETHODIMP OnFlush(DWORD)override{return S_OK;}
 void arm(){
  std::lock_guard<std::mutex> guard(lock);require(!armed&&!ready,"native read already pending");
  require(ResetEvent(event)!=0,"native async reset");armed=true;status=E_UNEXPECTED;
 }
 bool pending(){std::lock_guard<std::mutex> guard(lock);return armed;}
 void take(DWORD& st,DWORD& fl,LONGLONG& t,ComPtr<IMFSample>& value){
  require(WaitForSingleObject(event,10000)==WAIT_OBJECT_0,"native async read deadline");
  HRESULT hr;{
   std::lock_guard<std::mutex> guard(lock);require(armed&&ready,"native async completion absent");
   hr=status;st=stream;fl=flags;t=pts;value=std::move(sample);armed=false;ready=false;
  }ck(hr,"async ReadSample");
 }
};
static void native_callback_self_test(){
 ComPtr<NativeReadCallback> a,b;a.Attach(new NativeReadCallback());b.Attach(new NativeReadCallback());
 a->arm();b->arm();bool rejected=false;try{a->arm();}catch(...){rejected=true;}require(rejected,"duplicate async request");
 ComPtr<IMFSample> first,second;ck(MFCreateSample(&first),"callback fixture sample A");ck(MFCreateSample(&second),"callback fixture sample B");
 ck(first->SetSampleTime(10),"callback fixture PTS A");ck(second->SetSampleTime(20),"callback fixture PTS B");
 std::thread worker([a,b,first,second]{b->OnReadSample(S_OK,9,0,20,second.Get());a->OnReadSample(S_OK,7,0,10,first.Get());});worker.join();
 first.Reset();second.Reset();
 DWORD stream=0,flags=0;LONGLONG pts=0;ComPtr<IMFSample> sample;
 a->take(stream,flags,pts,sample);LONGLONG samplePts=0;require(sample&&SUCCEEDED(sample->GetSampleTime(&samplePts))&&samplePts==10&&stream==7&&pts==10&&!a->pending(),"first callback identity/lease");
 b->take(stream,flags,pts,sample);require(sample&&SUCCEEDED(sample->GetSampleTime(&samplePts))&&samplePts==20&&stream==9&&pts==20&&!b->pending(),"second callback identity/lease");
 a->arm();a->OnReadSample(E_FAIL,0,0,0,nullptr);rejected=false;try{a->take(stream,flags,pts,sample);}catch(...){rejected=true;}
 require(rejected&&!a->pending(),"callback error propagation");
}

class NativeSourceSession {
 ComPtr<ID3D11Device> dev;
 ComPtr<IUnknown> identity;
 ComPtr<NativeReadCallback> callback;
 ComPtr<IMFSourceReader> reader;
 LARGE_INTEGER issued{};
 LONGLONG prev=(std::numeric_limits<LONGLONG>::min)();
 DWORD actual_stream=0;bool seen=false;
public:
 ComPtr<IMFMediaType> native,current;
 bool hevc=false;UINT32 profile=0,w=0,h=0;
 DXGI_FORMAT dxformat=DXGI_FORMAT_UNKNOWN;
 struct Frame {ComPtr<IMFSample> sample;ComPtr<ID3D11Texture2D> texture;UINT sub=0;LONGLONG pts=0,read_ticks=0;D3D11_TEXTURE2D_DESC desc{};};
 NativeSourceSession(ID3D11Device* d,IMFDXGIDeviceManager* manager,const std::wstring& path,bool ten,const Plan* plan):dev(d){
  require(d&&manager,"native session owner absent");ck(dev.As(&identity),"device identity");
 ComPtr<IMFAttributes> attrs;ck(MFCreateAttributes(&attrs,4),"MFCreateAttributes");
 ck(attrs->SetUnknown(MF_SOURCE_READER_D3D_MANAGER,manager),"D3D manager attribute");
 if(plan&&plan->indexed){callback.Attach(new NativeReadCallback());ck(attrs->SetUnknown(MF_SOURCE_READER_ASYNC_CALLBACK,callback.Get()),"async source reader callback");}
 ck(attrs->SetUINT32(MF_SOURCE_READER_DISABLE_DXVA,FALSE),"enable DXVA");
 // DXVA is independent of hardware MFT enumeration. Do not combine
 // MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS with DISABLE_CONVERTERS.
 ck(attrs->SetUINT32(MF_READWRITE_DISABLE_CONVERTERS,TRUE),"disable converters");
 ck(MFCreateSourceReaderFromURL(path.c_str(),attrs.Get(),&reader),"open MP4");
 const DWORD video=MF_SOURCE_READER_FIRST_VIDEO_STREAM;
 ck(reader->SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS,FALSE),"disable streams");
 ck(reader->SetStreamSelection(video,TRUE),"select first video");
 
 ck(reader->GetNativeMediaType(video,0,&native),"native media type");
 GUID codec{};ck(native->GetGUID(MF_MT_SUBTYPE,&codec),"compressed subtype");
 hevc=codec==MFVideoFormat_HEVC;
 require(hevc||codec==MFVideoFormat_H264,"unsupported compressed subtype");
 ck(native->GetUINT32(MF_MT_MPEG2_PROFILE,&profile),"source codec profile");
 require(required_profile(hevc,ten,profile)!=0,"source profile/output depth mismatch");
 ck(MFGetAttributeSize(native.Get(),MF_MT_FRAME_SIZE,&w,&h),"native geometry");
 require(valid_geometry(w,h),"source geometry outside R12 budget");
 UINT32 interlace=0;
 ck(native->GetUINT32(MF_MT_INTERLACE_MODE,&interlace),"source interlace mode");
 require(interlace==MFVideoInterlace_Progressive,"progressive video required");
 UINT32 sar_n=0,sar_d=0;
 if(SUCCEEDED(MFGetAttributeRatio(native.Get(),MF_MT_PIXEL_ASPECT_RATIO,&sar_n,&sar_d)))
   require(sar_n!=0&&sar_n==sar_d,"non-square SAR");
 const GUID fmt=ten?MFVideoFormat_P010:MFVideoFormat_NV12;
 dxformat=ten?DXGI_FORMAT_P010:DXGI_FORMAT_NV12;
 // Query the actual adapter's video decoder profiles and supported output
 // formats. Do not infer codec support from vendor names or OS version.
 ComPtr<ID3D11VideoDevice> videoDevice;
 if(FAILED(dev->QueryInterface(IID_PPV_ARGS(&videoDevice))))throw CapabilityUnavailable{"D3D11 video device unavailable"};
 const GUID profileId=hevc?(ten?D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10:D3D11_DECODER_PROFILE_HEVC_VLD_MAIN):D3D11_DECODER_PROFILE_H264_VLD_NOFGT;
 bool supported=false;
 for(UINT i=0;i<videoDevice->GetVideoDecoderProfileCount();++i){
  GUID id{};BOOL formatOk=FALSE;
  if(FAILED(videoDevice->GetVideoDecoderProfile(i,&id))||id!=profileId)continue;
  if(FAILED(videoDevice->CheckVideoDecoderFormat(&id,dxformat,&formatOk))||!formatOk)continue;
  D3D11_VIDEO_DECODER_DESC vd{};vd.Guid=id;vd.SampleWidth=w;vd.SampleHeight=h;vd.OutputFormat=dxformat;
  UINT configs=0;if(SUCCEEDED(videoDevice->GetVideoDecoderConfigCount(&vd,&configs))&&configs>0)supported=true;
 }
 if(!supported)throw CapabilityUnavailable{"codec profile / output format / geometry unsupported by adapter"};
 ComPtr<IMFMediaType> want;ck(MFCreateMediaType(&want),"create output type");
 ck(want->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Video),"video output major type");
 ck(want->SetGUID(MF_MT_SUBTYPE,fmt),"output subtype");
 ck(reader->SetCurrentMediaType(video,nullptr,want.Get()),"negotiate decoder output");
 ck(reader->GetCurrentMediaType(video,&current),"current output");
 GUID actual{};ck(current->GetGUID(MF_MT_SUBTYPE,&actual),"actual output subtype");
 require(actual==fmt,"decoder output subtype mismatch");
 UINT32 ow=0,oh=0;ck(MFGetAttributeSize(current.Get(),MF_MT_FRAME_SIZE,&ow,&oh),"output geometry");
 require(ow==w&&oh==h,"output geometry changed");

  if(plan)color_contract(native.Get(),current.Get(),*plan,ten,w,h);
 }
 bool pending(){return callback&&callback->pending();}
 void prefetch(){
  require(callback&&!callback->pending(),"native prefetch state");
  callback->arm();QueryPerformanceCounter(&issued);
  HRESULT hr=reader->ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM,0,nullptr,nullptr,nullptr,nullptr);if(FAILED(hr))ck(dev->GetDeviceRemovedReason(),"async decoder device status");ck(hr,"issue async ReadSample");
 }
 Frame read(const Request* request){
  const DWORD video=MF_SOURCE_READER_FIRST_VIDEO_STREAM;
   if(request&&request->seek){
    require(!pending(),"native seek with outstanding read");
    PROPVARIANT at{};at.vt=VT_I8;at.hVal.QuadPart=request->pts;
    if(FAILED(reader->SetCurrentPosition(GUID_NULL,at))){ck(dev->GetDeviceRemovedReason(),"seek device status");throw SeekFailure{};}prev=(std::numeric_limits<LONGLONG>::min)();
   }
   DWORD stream=0,flags=0;LONGLONG pts=0;ComPtr<IMFSample> sample;
   LARGE_INTEGER start{},end{};QueryPerformanceCounter(&start);
   if(callback){if(!pending())prefetch();start=issued;try{callback->take(stream,flags,pts,sample);}catch(...){ck(dev->GetDeviceRemovedReason(),"async sample device status");throw;}}
   else ck(reader->ReadSample(video,0,&stream,&flags,&pts,&sample),"ReadSample");
   QueryPerformanceCounter(&end);
   if(flags==MF_SOURCE_READERF_ENDOFSTREAM&&!sample){require(!request,"premature session EOS");return {}; }
   require(flags==0&&sample,"unexpected stream flag/type change/missing sample");
   if(!seen)actual_stream=stream;else require(stream==actual_stream,"stream identity changed");
   LONGLONG st=0;ck(sample->GetSampleTime(&st),"sample timestamp");
   require(st==pts&&pts>prev,"nonmonotonic or mismatched PTS");prev=pts;
   if(request&&!pts_match(pts,request->pts)){
    if(request->seek)throw SeekFailure{};
    require(false,"PTS differs from independent index");
   }
   DWORD n=0;ck(sample->GetBufferCount(&n),"GetBufferCount");require(n==1,"unexpected buffer count");
   ComPtr<IMFMediaBuffer> buffer;ck(sample->GetBufferByIndex(0,&buffer),"GetBufferByIndex");
   ComPtr<IMFDXGIBuffer> surface;ck(buffer.As(&surface),"DXGI surface required");
   ComPtr<ID3D11Texture2D> texture;
   ck(surface->GetResource(IID_PPV_ARGS(&texture)),"GetResource texture");
   UINT sub=0;ck(surface->GetSubresourceIndex(&sub),"GetSubresourceIndex");
   D3D11_TEXTURE2D_DESC desc{};texture->GetDesc(&desc);
   require(valid_surface(desc,w,h,dxformat,sub),"surface layout/binding/depth mismatch");
   ComPtr<ID3D11Device> owner;texture->GetDevice(&owner);
   ComPtr<IUnknown> owner_id;ck(owner.As(&owner_id),"surface device identity");
   require(owner_id.Get()==identity.Get(),"surface device mismatch");

   seen=true;return Frame{sample,texture,sub,pts,end.QuadPart-start.QuadPart,desc};
 }
};
