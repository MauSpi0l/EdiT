// EdiT native Windows HDR presentation sidecar. No browser or codec dependencies.
// Pipe protocol: READY "OKAY"; each packet = 4-byte magic PQ10 + u32 byte count +
// u64 editorial frame (LE), then packed R10G10B10A2. ACK "DONE" + frame LE after Present.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d11.h>
#include <dxgi1_6.h>
#include <wrl/client.h>
#include <cstdint>
#include <vector>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <stdexcept>
#include <string>
#include <algorithm>
using Microsoft::WRL::ComPtr;
struct DeviceLost{};
static void check(HRESULT hr,const char* stage){if(hr==DXGI_ERROR_DEVICE_REMOVED||hr==DXGI_ERROR_DEVICE_RESET||hr==DXGI_ERROR_DEVICE_HUNG||hr==DXGI_ERROR_DRIVER_INTERNAL_ERROR)throw DeviceLost{};if(FAILED(hr))throw std::runtime_error(std::string(stage)+" HRESULT "+std::to_string(static_cast<unsigned long>(hr)));}
static void require(bool v,const char* msg){if(!v)throw std::runtime_error(msg);}
static HANDLE in=GetStdHandle(STD_INPUT_HANDLE),out=GetStdHandle(STD_OUTPUT_HANDLE);
static bool running=true;
static LRESULT CALLBACK wnd(HWND h,UINT m,WPARAM w,LPARAM l){
 if(m==WM_CLOSE){DestroyWindow(h);return 0;}
 if(m==WM_DESTROY){running=false;PostQuitMessage(0);return 0;}
 return DefWindowProcW(h,m,w,l);
}
static void pump(){MSG m;while(PeekMessageW(&m,nullptr,0,0,PM_REMOVE)){if(m.message==WM_QUIT)running=false;TranslateMessage(&m);DispatchMessageW(&m);}}
static void send_exact(const void* p,DWORD size){DWORD n=0;require(WriteFile(out,p,size,&n,nullptr)&&n==size,"ack pipe");}
static void ack(const char* s){send_exact(s,4);}
static bool read_exact(void* v,DWORD n){
 auto p=static_cast<unsigned char*>(v);
 while(n&&running){pump();DWORD avail=0;
  if(!PeekNamedPipe(in,nullptr,0,nullptr,&avail,nullptr))return false;
  if(!avail){MsgWaitForMultipleObjects(0,nullptr,FALSE,5,QS_ALLINPUT);continue;}
  DWORD got=0;if(!ReadFile(in,p,n<avail?n:avail,&got,nullptr)||!got)return false;p+=got;n-=got;
 }return n==0;
}
static void hdr_output(IDXGISwapChain3* swap,IDXGIFactory2* factory){
 // If Windows reports changed output topology/color state, fail closed; the
 // host may relaunch, re-negotiate and resume. Never send PQ to an SDR output.
 require(factory->IsCurrent(),"display configuration changed; reopen HDR monitor");
 ComPtr<IDXGIOutput> output;check(swap->GetContainingOutput(&output),"GetContainingOutput");
 ComPtr<IDXGIOutput6> advanced;check(output.As(&advanced),"IDXGIOutput6");
 DXGI_OUTPUT_DESC1 desc{};check(advanced->GetDesc1(&desc),"GetDesc1");
 require(desc.ColorSpace==DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020&&desc.BitsPerColor>=10,"HDR output not active");
 UINT support=0;check(swap->CheckColorSpaceSupport(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,&support),"CheckColorSpaceSupport");
 require((support&DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT)!=0,"PQ presentation unsupported");
}
static bool primary_hdr(){
 ComPtr<IDXGIFactory1> factory;check(CreateDXGIFactory1(IID_PPV_ARGS(&factory)),"probe factory");
 POINT origin{0,0};HMONITOR primary=MonitorFromPoint(origin,MONITOR_DEFAULTTOPRIMARY);
 for(UINT a=0;;++a){ComPtr<IDXGIAdapter1> adapter;HRESULT hr=factory->EnumAdapters1(a,&adapter);if(hr==DXGI_ERROR_NOT_FOUND)break;check(hr,"probe adapter");
  for(UINT i=0;;++i){ComPtr<IDXGIOutput> output;hr=adapter->EnumOutputs(i,&output);if(hr==DXGI_ERROR_NOT_FOUND)break;check(hr,"probe output");
   ComPtr<IDXGIOutput6> advanced;if(FAILED(output.As(&advanced)))continue;DXGI_OUTPUT_DESC1 d{};if(FAILED(advanced->GetDesc1(&d)))continue;
   if(d.Monitor==primary&&d.AttachedToDesktop)return d.BitsPerColor>=10&&d.ColorSpace==DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
  }
 }return false;
}
static uint32_t le32(const unsigned char* p){return uint32_t(p[0])|(uint32_t(p[1])<<8)|(uint32_t(p[2])<<16)|(uint32_t(p[3])<<24);}
#include "resident.hpp"
#include "physical_trace.hpp"
static void ck(HRESULT hr,const char* stage){check(hr,stage);}
#include "unified_owner.hpp"
static std::wstring utf8_path(const unsigned char* data,UINT n){
 require(n>0&&n<=32768&&std::memchr(data,0,n)==nullptr,"native path length/encoding");
 const char* p=reinterpret_cast<const char*>(data);int count=MultiByteToWideChar(CP_UTF8,MB_ERR_INVALID_CHARS,p,int(n),nullptr,0);require(count>0,"native path UTF8");
 std::wstring s(count,L'\0');require(MultiByteToWideChar(CP_UTF8,MB_ERR_INVALID_CHARS,p,int(n),s.data(),count)==count,"native path conversion");return s;
}
int main(int argc,char** argv){try{
 if(argc==2&&std::strcmp(argv[1],"--resident-self-test")==0)return resident_self_test();
 if(argc==2&&std::strcmp(argv[1],"--resident-hardware-test")==0)return resident_self_test(true);
 if(argc==2&&std::strcmp(argv[1],"--unified-self-test")==0)return owner_self_test();
 if(argc==2&&std::strcmp(argv[1],"--probe")==0)return primary_hdr()?0:3;
 if(argc==2&&std::strcmp(argv[1],"--self-test")==0){const unsigned char b[]={1,2,3,4};return le32(b)==0x04030201u?0:1;}
 const bool unified=argc==4&&std::strcmp(argv[1],"--unified")==0;
 require(argc==3||unified,"usage: edit-hdr-presenter [--unified] WIDTH HEIGHT");
 const auto w=std::stoul(argv[unified?2:1]),h=std::stoul(argv[unified?3:2]);require(w>=2&&h>=2&&w<=3840&&h<=2160,"geometry");
 require(GetFileType(in)==FILE_TYPE_PIPE&&GetFileType(out)==FILE_TYPE_PIPE,"private pipes required");
 WNDCLASSW wc{};wc.lpfnWndProc=wnd;wc.hInstance=GetModuleHandleW(nullptr);wc.lpszClassName=L"EdiTHdrNativeMonitor";wc.hCursor=LoadCursorW(nullptr,MAKEINTRESOURCEW(32512));
 require(RegisterClassW(&wc)!=0,"RegisterClass");
 int dw=static_cast<int>(w),dh=static_cast<int>(h);const int mw=GetSystemMetrics(SM_CXSCREEN)*3/4,mh=GetSystemMetrics(SM_CYSCREEN)*3/4;
 const double scale=(std::min)(1.0,(std::min)(double(mw)/dw,double(mh)/dh));dw=int(dw*scale);dh=int(dh*scale);
 const DWORD style=WS_OVERLAPPED|WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX;
 RECT rect{0,0,dw,dh};AdjustWindowRect(&rect,style,FALSE);
 HWND hwnd=CreateWindowExW(0,wc.lpszClassName,L"EdiT — Native HDR PQ10",style,(GetSystemMetrics(SM_CXSCREEN)-rect.right+rect.left)/2,(GetSystemMetrics(SM_CYSCREEN)-rect.bottom+rect.top)/2,rect.right-rect.left,rect.bottom-rect.top,nullptr,nullptr,wc.hInstance,nullptr);
 require(hwnd!=nullptr,"CreateWindow");
 ComPtr<ID3D11Device> device;ComPtr<ID3D11DeviceContext> context;D3D_FEATURE_LEVEL level;
 check(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,D3D11_CREATE_DEVICE_BGRA_SUPPORT|(unified?D3D11_CREATE_DEVICE_VIDEO_SUPPORT:0),nullptr,0,D3D11_SDK_VERSION,&device,&level,&context),"D3D11 hardware device");
 ComPtr<IDXGIDevice> dx;check(device.As(&dx),"IDXGIDevice");ComPtr<IDXGIAdapter> adapter;check(dx->GetAdapter(&adapter),"GetAdapter");
 ComPtr<IDXGIAdapter1> actual;check(adapter.As(&actual),"adapter identity");DXGI_ADAPTER_DESC1 ad{};check(actual->GetDesc1(&ad),"adapter descriptor");require((ad.Flags&DXGI_ADAPTER_FLAG_SOFTWARE)==0,"software GPU forbidden in native presentation");std::fprintf(stderr,"EdiT hardware adapter vendor=%04x device=%04x LUID=%08x:%08x\n",ad.VendorId,ad.DeviceId,static_cast<unsigned>(ad.AdapterLuid.HighPart),ad.AdapterLuid.LowPart);
 ComPtr<IDXGIFactory2> factory;check(adapter->GetParent(IID_PPV_ARGS(&factory)),"factory");
 DXGI_SWAP_CHAIN_DESC1 sd{};sd.Width=static_cast<UINT>(w);sd.Height=static_cast<UINT>(h);sd.Format=DXGI_FORMAT_R10G10B10A2_UNORM;sd.SampleDesc.Count=1;sd.BufferUsage=DXGI_USAGE_RENDER_TARGET_OUTPUT;sd.BufferCount=2;sd.Scaling=DXGI_SCALING_STRETCH;sd.SwapEffect=DXGI_SWAP_EFFECT_FLIP_DISCARD;sd.AlphaMode=DXGI_ALPHA_MODE_IGNORE;sd.Flags=DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
 ComPtr<IDXGISwapChain1> s1;check(factory->CreateSwapChainForHwnd(device.Get(),hwnd,&sd,nullptr,nullptr,&s1),"CreateSwapChainForHwnd");check(factory->MakeWindowAssociation(hwnd,DXGI_MWA_NO_ALT_ENTER),"MakeWindowAssociation");
 ComPtr<IDXGISwapChain3> swap;check(s1.As(&swap),"IDXGISwapChain3");
 check(swap->SetMaximumFrameLatency(1),"SetMaximumFrameLatency");
 HANDLE waitable=swap->GetFrameLatencyWaitableObject();require(waitable!=nullptr,"waitable swapchain");
 ShowWindow(hwnd,SW_SHOWNOACTIVATE);pump();
 hdr_output(swap.Get(),factory.Get());check(swap->SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020),"SetColorSpace1");
 const DWORD size=static_cast<DWORD>(w*h*4);std::vector<unsigned char> bytes;std::unique_ptr<ResidentGpu> gpu;bool building=false,tileOpen=false,nativePhase=false;uint64_t active=0;UINT tileX=0,tileY=0,tileW=0,tileH=0;
 std::unique_ptr<UnifiedGpuOwner> owner;
 if(unified)owner=std::make_unique<UnifiedGpuOwner>(device.Get(),context.Get(),UINT(w),UINT(h),resident_slots(UINT(w),UINT(h)));
 PhysicalTrace trace;uint64_t dispatches=0,lastNative=0;
 ack("OKAY");
 while(running){
  unsigned char header[16];if(!read_exact(header,16))break;
  const UINT len=le32(header+4);const uint64_t id=le64(header+8);
  auto is=[&](const char* tag){return std::memcmp(header,tag,4)==0;};
  auto payload=[&](UINT n){require(len==n,"resident packet length");bytes.resize(n);if(n)require(read_exact(bytes.data(),n),"resident packet truncated");};
  if(is("NSET")||is("NGET")||is("NCLS")||is("NADV")||is("NLYR")||is("NREL")||is("NINF")){
   require(bool(owner),"native owner unavailable");
   if(is("NINF")){require(!building,"native stats during frame");payload(0);auto v=owner->stats();ack("NSTA");send_exact(header+8,8);send_exact(v.data(),56);continue;}
   if(is("NREL")){require(building&&nativePhase&&active==id,"native release outside preparation");payload(4);owner->release(le32(bytes.data()));ack("NEND");send_exact(header+8,8);auto v=owner->used();send_exact(&v,8);continue;}
   if(is("NADV")){
    require(building&&nativePhase&&active==id,"native advance outside frame");payload(8);
    UINT source=le32(bytes.data()),reason=0;
    try{auto receipt=owner->advance(source,le32(bytes.data()+4),id);
     ack("NRDY");send_exact(header+8,8);send_exact(&receipt.pts,8);send_exact(&receipt.logicalBytes,8);send_exact(&receipt.opens,8);send_exact(receipt.audit.data(),32);
    }catch(const NativeBudgetUnavailable&){reason=2;}catch(const SeekFailure&){reason=3;}
    if(reason){owner->discard_failed(source);ack("NCPU");send_exact(header+8,8);send_exact(&reason,4);}continue;
   }
   if(is("NLYR")){
    require(building&&tileOpen&&active==id&&gpu,"native layer outside tile");payload(64);
    float f[14];for(UINT i=0;i<14;++i){f[i]=read_f32(bytes.data()+8+i*4);require(std::isfinite(f[i]),"nonfinite editorial parameter");}
    require(f[0]>=.05f&&f[0]<=8&&std::abs(f[1])<=4&&std::abs(f[2])<=4&&std::abs(f[3])<=64&&f[4]>=0&&f[4]<=1&&f[5]>=.0625f&&f[5]<=16&&(f[6]==0||f[6]==1)&&(f[7]==0||f[7]==1||f[7]==2)&&std::abs(f[8])<=2&&std::abs(f[9])<=2&&f[10]>=.001f&&f[10]<=4&&f[11]>=.001f&&f[11]<=4&&f[12]>=0&&f[12]<=1&&(f[13]==0||f[13]==1),"editorial parameter bounds");
    PlaneBridge::Editorial e{UINT(w),UINT(h),UINT(w),UINT(h),f[0],f[1],f[2],f[3],f[4],f[5],f[6],f[7],f[8],f[9],f[10],f[11],f[12],f[13]};
    owner->layer(le32(bytes.data()),le32(bytes.data()+4),id,*gpu,tileX,tileY,tileW,tileH,e);++dispatches;continue;
   }
   require(!building||(is("NSET")&&nativePhase&&active==id),"native command during frame");
   if(is("NSET")){
    require(len>=14&&len<=65548,"native open length");payload(len);
    UINT source=le32(bytes.data()),depth=le32(bytes.data()+4),n=le32(bytes.data()+8);
    require((depth==8||depth==10)&&n>0&&n<len-12,"native open shape");
    auto path=utf8_path(bytes.data()+12,n),plan=utf8_path(bytes.data()+12+n,len-12-n);
    UINT reason=0;
    try{owner->open(source,depth==10,path,plan);}
    catch(const CapabilityUnavailable&){if(!building)throw;reason=1;}
    catch(const NativeBudgetUnavailable&){if(!building)throw;reason=2;}
    ack(reason?"NCPU":"NACK");send_exact(header+8,8);if(reason)send_exact(&reason,4);
   }else if(is("NGET")){
    payload(12);require(id>lastNative,"native request identity replay");UINT source=le32(bytes.data()),step=le32(bytes.data()+4),slot=le32(bytes.data()+8);
    if(!gpu)gpu=std::make_unique<ResidentGpu>(device.Get(),context.Get(),UINT(w),UINT(h),resident_slots(UINT(w),UINT(h)));
    auto receipt=owner->prepare(source,step,slot,id,*gpu);lastNative=id;
    ack("NRDY");send_exact(header+8,8);send_exact(&receipt.pts,8);send_exact(&receipt.logicalBytes,8);send_exact(&receipt.opens,8);send_exact(receipt.audit.data(),32);
   }else{payload(4);owner->close(le32(bytes.data()));if(gpu)gpu->invalidate_all();ack("NEND");send_exact(header+8,8);}
   continue;
  }
  if(is("GBEG")){
   require(!building,"nested resident frame");payload(12);
   if(!gpu)gpu=std::make_unique<ResidentGpu>(device.Get(),context.Get(),UINT(w),UINT(h),resident_slots(UINT(w),UINT(h)));
   gpu->begin(le32(bytes.data()),id,read_f32(bytes.data()+4),read_f32(bytes.data()+8));building=true;nativePhase=true;active=id;if(owner)owner->begin_frame();continue;
  }
  if(is("TILE")||is("LAYR")||is("SOLI")||is("GEXP")||is("GAFF")||is("GCRV")||is("TEND")||is("GEND")){
   require(gpu&&building&&active==id,"resident build identity");
   if(is("TILE")){nativePhase=false;payload(16);tileX=le32(bytes.data());tileY=le32(bytes.data()+4);tileW=le32(bytes.data()+8);tileH=le32(bytes.data()+12);gpu->begin_tile(tileX,tileY,tileW,tileH);tileOpen=true;++dispatches;}
   else if(is("LAYR")){payload(gpu->layer_bytes());gpu->layer(bytes.data(),len);++dispatches;}
   else if(is("SOLI")){payload(16);float rgba[4];for(UINT i=0;i<4;i++)rgba[i]=read_f32(bytes.data()+4*i);gpu->solid(rgba);++dispatches;}
   else if(is("GEXP")){require(tileOpen,"resident exposure outside tile");payload(8);gpu->scene_exposure(read_f32(bytes.data()),read_f32(bytes.data()+4));++dispatches;}
   else if(is("GAFF")){require(tileOpen,"resident affine outside tile");payload(144);float data[36];for(UINT i=0;i<36;i++)data[i]=read_f32(bytes.data()+i*4);gpu->scene_affine(data);++dispatches;}
   else if(is("GCRV")){require(tileOpen&&len>=64&&len<=8192&&(len-16)%32==16,"resident curve packet bounds");payload(len);std::vector<float> coefficients;for(UINT i=16;i<len;i+=4)coefficients.push_back(read_f32(bytes.data()+i));gpu->scene_curve(coefficients.data(),UINT(coefficients.size()/4),le32(bytes.data()),le32(bytes.data()+4),read_f32(bytes.data()+8),read_f32(bytes.data()+12));++dispatches;}
   else if(is("TEND")){payload(0);gpu->end_tile();tileOpen=false;++dispatches;}
   else{payload(0);gpu->finish();building=false;ack("RDY8");send_exact(header+8,8);}
   continue;
  }
  if(is("SCOP")){require(!building&&gpu,"scope requires a finished resident frame");payload(8);std::array<UINT,64*36+257> words{};std::array<uint64_t,5> timing{};uint64_t sampled=0;UINT kind=le32(bytes.data()+4);require(kind<=1,"scope kind");UINT ready=gpu->sample_scope(le32(bytes.data()),id,kind,sampled,words,timing)?1:0;ack("SC03");send_exact(header+8,8);send_exact(&ready,4);if(ready){send_exact(&sampled,8);send_exact(timing.data(),UINT(timing.size()*sizeof(uint64_t)));send_exact(words.data(),UINT(words.size()*sizeof(UINT)));}continue;}
  require(!building,"presentation before frame completion");ID3D11Texture2D* resident=nullptr;
  if(is("SHOW")){payload(4);require(bool(gpu),"resident surface absent");resident=gpu->texture(le32(bytes.data()),id);}
  else{require(is("PQ10"),"invalid frame packet");payload(size);}
  hdr_output(swap.Get(),factory.Get());
  for(;;){DWORD result=MsgWaitForMultipleObjects(1,&waitable,FALSE,2000,QS_ALLINPUT);if(result==WAIT_OBJECT_0)break;if(result==WAIT_OBJECT_0+1){pump();if(!running)break;continue;}check(device->GetDeviceRemovedReason(),"swapchain device status");throw std::runtime_error("swapchain wait failed");}
  if(!running)break;
  check(device->GetDeviceRemovedReason(),"pre-present device status");
  ComPtr<ID3D11Texture2D> buffer;check(swap->GetBuffer(0,IID_PPV_ARGS(&buffer)),"back buffer");
  if(resident)context->CopyResource(buffer.Get(),resident);else context->UpdateSubresource(buffer.Get(),0,nullptr,bytes.data(),static_cast<UINT>(w*4),0);
  buffer.Reset();
  const int64_t before=trace.enabled()?PhysicalTrace::now():0;
  const HRESULT presented=swap->Present(1,0);
  const int64_t after=trace.enabled()?PhysicalTrace::now():0;
  check(presented,"Present");require(presented==S_OK,"Present failed or occluded");
  trace.record(id,before,after,swap.Get(),ad,resident!=nullptr,dispatches);
  ack("DONE");send_exact(header+8,8);
 }
 CloseHandle(waitable);return 0;
 }catch(const DeviceLost&){std::fprintf(stderr,"DXGI device lost\n");return 6;}catch(const NativeBudgetUnavailable&){std::fprintf(stderr,"native GPU budget unavailable\n");return 7;}catch(const SeekFailure&){std::fprintf(stderr,"unified seek rejected\n");return 4;}catch(const CapabilityUnavailable& e){std::fprintf(stderr,"%s\n",e.stage);return 5;}catch(const std::exception& e){std::fprintf(stderr,"%s\n",e.what());return 2;}}
