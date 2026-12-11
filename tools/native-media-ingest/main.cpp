// R12 experimental Windows native decoder surface probe. No FFmpeg or CPU pixel readback.
// A decoder-bound texture is evidence of the negotiated surface, NOT measured GPU execution.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d11.h>
#include <d3d10.h>
#include <dxgi.h>
#include <dxgi1_4.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <codecapi.h>
#include <wrl/client.h>
#include <iostream>
#include <stdexcept>
#include <string>
#include <limits>
#include <cwctype>
#include <climits>
#include <filesystem>
#include <fstream>
#include <memory>
using Microsoft::WRL::ComPtr;
static void require(bool ok,const char* msg){if(!ok)throw std::runtime_error(msg);}
struct Failure {const char* stage; HRESULT hr;};
static void ck(HRESULT hr,const char* stage){if(FAILED(hr))throw Failure{stage,hr};}
struct Apartment {
 Apartment(){ck(CoInitializeEx(nullptr,COINIT_MULTITHREADED),"CoInitializeEx");}
 ~Apartment(){CoUninitialize();}
};
struct MediaFoundation {
 MediaFoundation(){ck(MFStartup(MF_VERSION,MFSTARTUP_FULL),"MFStartup");}
 ~MediaFoundation(){MFShutdown();}
};
#include "native_session.hpp"
static void emit_attr(IMFAttributes* a,const GUID& key,const char* name){
 UINT32 v=0;std::cout<<",\""<<name<<"\":";
 if(SUCCEEDED(a->GetUINT32(key,&v)))std::cout<<v;else std::cout<<"null";
}
static void emit_color(IMFAttributes* a){
 emit_attr(a,MF_MT_VIDEO_PRIMARIES,"primaries");emit_attr(a,MF_MT_TRANSFER_FUNCTION,"transfer");
 emit_attr(a,MF_MT_YUV_MATRIX,"matrix");emit_attr(a,MF_MT_VIDEO_NOMINAL_RANGE,"range");
 emit_attr(a,MF_MT_VIDEO_CHROMA_SITING,"chroma_siting");
}
static void check(HRESULT hr,const char* stage){ck(hr,stage);}
static uint32_t le32(const unsigned char* p){return uint32_t(p[0])|(uint32_t(p[1])<<8)|(uint32_t(p[2])<<16)|(uint32_t(p[3])<<24);}
#include "plane_bridge.hpp"
#include "color_fixture.hpp"
#include "editorial_fixture.hpp"
static int self_test(){
 D3D11_TEXTURE2D_DESC d{};d.Width=1920;d.Height=1088;d.Format=DXGI_FORMAT_P010;d.ArraySize=8;d.MipLevels=1;
 d.SampleDesc.Count=1;d.Usage=D3D11_USAGE_DEFAULT;d.BindFlags=D3D11_BIND_DECODER;
 require(valid_surface(d,1920,1080,DXGI_FORMAT_P010,7),"valid padded surface rejected");
 require(!valid_surface(d,1920,1080,DXGI_FORMAT_NV12,7),"8-bit downgrade accepted");
 require(!valid_surface(d,1920,1080,DXGI_FORMAT_P010,8),"invalid subresource accepted");
 require(!valid_surface(d,1919,1080,DXGI_FORMAT_P010,0),"odd dimensions accepted");
 d.CPUAccessFlags=D3D11_CPU_ACCESS_READ;require(!valid_surface(d,1920,1080,DXGI_FORMAT_P010,0),"CPU surface accepted");
 require(required_profile(true,true,eAVEncH265VProfile_Main_420_10),"Main10 rejected");
 require(!required_profile(true,true,eAVEncH265VProfile_Main_420_8),"Main8 accepted as Main10");
 require(!required_profile(false,true,100),"AVC 10-bit incorrectly admitted");
 require(pts_match(333667,333666)&&!pts_match(333669,333666),"PTS rounding contract");
 std::cout<<"{\"self_test\":\"passed\",\"physical\":\"NOT_MEASURED\"}\n";return 0;
}
static int probe(const std::wstring& path,bool ten,unsigned limit,const Plan* plan=nullptr){
 Apartment com;MediaFoundation mf;
 ComPtr<ID3D11Device> dev;ComPtr<ID3D11DeviceContext> ctx;D3D_FEATURE_LEVEL level{};
 if(FAILED(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
     nullptr,0,D3D11_SDK_VERSION,&dev,&level,&ctx)))throw CapabilityUnavailable{"D3D11 hardware video device unavailable"};
 ComPtr<ID3D10Multithread> mt;ck(ctx.As(&mt),"D3D multithread");mt->SetMultithreadProtected(TRUE);
 ComPtr<IDXGIDevice> dx;ck(dev.As(&dx),"IDXGIDevice");
 ComPtr<IDXGIAdapter> ad;ck(dx->GetAdapter(&ad),"GetAdapter");
 ComPtr<IDXGIAdapter3> memory; (void)ad.As(&memory);
 ComPtr<IDXGIAdapter1> ad1;ck(ad.As(&ad1),"IDXGIAdapter1");
 DXGI_ADAPTER_DESC1 adapter{};ck(ad1->GetDesc1(&adapter),"GetDesc1");
 require(!(adapter.Flags&DXGI_ADAPTER_FLAG_SOFTWARE),"software adapter forbidden");
 ComPtr<IMFDXGIDeviceManager> manager;UINT token=0;
 ck(MFCreateDXGIDeviceManager(&token,&manager),"MFCreateDXGIDeviceManager");
 ck(manager->ResetDevice(dev.Get(),token),"ResetDevice");
 NativeSourceSession session(dev.Get(),manager.Get(),path,ten,plan);
 const auto w=session.w,h=session.h,profile=session.profile;const bool hevc=session.hevc;
 auto& native=session.native;auto& current=session.current;
 std::unique_ptr<PlaneBridge> bridge;std::unique_ptr<ResidentGpu> resident;std::ifstream reference;
 if(plan&&!plan->reference.empty()){reference.open(std::filesystem::path(plan->reference),std::ios::binary);require(bool(reference),"reference file unavailable");}
 if(plan){bridge=std::make_unique<PlaneBridge>(dev.Get(),ctx.Get(),w,h,ten,plan->signal,plan->full!=0);resident=std::make_unique<ResidentGpu>(dev.Get(),ctx.Get(),w,h,1);}
 LARGE_INTEGER frequency{};require(QueryPerformanceFrequency(&frequency)!=0&&frequency.QuadPart>0,"QPC unavailable");
 std::cout<<"{\"kind\":\"header\",\"schema\":1,\"codec\":\""<<(hevc?"hevc":"h264")<<"\",\"profile\":"<<profile
 <<",\"format\":\""<<(ten?"p010":"nv12")<<"\",\"width\":"<<w<<",\"height\":"<<h
 <<",\"adapter_luid_high\":"<<adapter.AdapterLuid.HighPart<<",\"adapter_luid_low\":"<<adapter.AdapterLuid.LowPart
 <<",\"vendor_id\":"<<adapter.VendorId<<",\"device_id\":"<<adapter.DeviceId<<",\"qpc_frequency\":"<<frequency.QuadPart
 <<",\"native_color\":{";std::cout<<"\"observed\":true";emit_color(native.Get());
 std::cout<<"},\"output_color\":{\"observed\":true";emit_color(current.Get());
 std::cout<<"},\"physical\":\"NOT_MEASURED\"}\n";
 LARGE_INTEGER sessionStart{};QueryPerformanceCounter(&sessionStart);
 unsigned count=0;bool eos=false;
 while(count<limit){
   LARGE_INTEGER requestStart{},composed{},composeStart{};QueryPerformanceCounter(&requestStart);
   auto frame=session.read(plan?&plan->frames[count]:nullptr);
   if(!frame.sample){eos=true;break;}
   const auto pts=frame.pts;const auto sub=frame.sub;const auto& desc=frame.desc;
   std::array<UINT,8> audit{};
   QueryPerformanceCounter(&composeStart);
   if(bridge)audit=bridge->compose(*resident,0,frame.texture.Get(),sub,count);
   QueryPerformanceCounter(&composed);
   if(bridge&&reference.is_open())bridge->compare_reference(reference);
   DXGI_QUERY_VIDEO_MEMORY_INFO info{};
   bool memoryOk=memory&&SUCCEEDED(memory->QueryVideoMemoryInfo(0,DXGI_MEMORY_SEGMENT_GROUP_LOCAL,&info));
   std::cout<<"{\"kind\":\"frame\",\"ordinal\":"<<(plan?plan->frames[count].ordinal:count)<<",\"pts_100ns\":"<<pts
   <<",\"subresource\":"<<sub<<",\"array_size\":"<<desc.ArraySize<<",\"texture_width\":"<<desc.Width
   <<",\"texture_height\":"<<desc.Height<<",\"read_qpc_ticks\":"<<frame.read_ticks
   <<",\"compose_qpc_ticks\":"<<(composed.QuadPart-composeStart.QuadPart)<<",\"request_qpc_ticks\":"<<(composed.QuadPart-requestStart.QuadPart)
   <<",\"local_usage_bytes\":";
   if(memoryOk)std::cout<<info.CurrentUsage;else std::cout<<"null";
   std::cout<<",\"local_budget_bytes\":";if(memoryOk)std::cout<<info.Budget;else std::cout<<"null";
   if(bridge)std::cout<<",\"gpu_copies\":1,\"pixel_readback_bytes\":"<<(reference.is_open()?uint64_t(w)*h*3*(ten?2:1)/2:0)
   <<",\"reference_plane_exact\":"<<(reference.is_open()?"true":"null")<<",\"audit_readback_bytes\":32,\"yuv_audit\":["<<audit[0]<<","<<audit[1]<<","<<audit[2]<<","<<audit[3]<<","<<audit[4]<<","<<audit[5]<<","<<audit[6]<<","<<audit[7]<<"],\"resident_pq10\":true";
   std::cout<<"}\n";
   ++count;
 }
 require(count>0,"no decoded samples");if(reference.is_open())require(reference.peek()==std::char_traits<char>::eof(),"extra reference bytes");
 LARGE_INTEGER sessionEnd{};QueryPerformanceCounter(&sessionEnd);
 std::cout<<"{\"kind\":\"complete\",\"session_qpc_ticks\":"<<(sessionEnd.QuadPart-sessionStart.QuadPart)<<",\"frames\":"<<count<<",\"eos\":"<<(eos?"true":"false")
 <<",\"surface_contract\":\"passed\",\"physical\":\"NOT_MEASURED\"}\n";
 return 0;
}
int wmain(int argc,wchar_t** argv){
 try{
  if(argc==2&&std::wstring(argv[1])==L"--self-test")return self_test();
  if(argc==2&&std::wstring(argv[1])==L"--shader-self-test"){
   ComPtr<ID3DBlob> code,errors;
   HRESULT hr=D3DCompile(ingest_hlsl,std::strlen(ingest_hlsl),nullptr,nullptr,nullptr,"cs","cs_5_0",D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_IEEE_STRICTNESS,0,&code,&errors);
   if(FAILED(hr)&&errors)std::fprintf(stderr,"%.*s\n",int(errors->GetBufferSize()),static_cast<const char*>(errors->GetBufferPointer()));
   ck(hr,"ingest HLSL self-test");return resident_self_test();
  }
  if(argc==3&&std::wstring(argv[1])==L"--editorial-fixture")return editorial_fixture(argv[2]);
  if(argc==3&&std::wstring(argv[1])==L"--color-fixture")return color_fixture(argv[2]);
  if(argc==5&&std::wstring(argv[1])==L"--plan"){
   std::wstring fmt=argv[3];require(fmt==L"nv12"||fmt==L"p010","invalid requested format");
   auto plan=read_plan(argv[4]);require(!plan.indexed,"indexed plans require unified timeline");return probe(local_mp4(argv[2]),fmt==L"p010",static_cast<unsigned>(plan.frames.size()),&plan);
  }
  require(argc==4,"usage: edit-native-ingest.exe FILE.mp4 nv12|p010 MAX_FRAMES (1..600)");
  std::wstring format=argv[2];require(format==L"nv12"||format==L"p010","invalid requested format");
  std::wstring s=argv[3];require(!s.empty()&&s.size()<=3,"invalid frame limit");
  unsigned limit=0;for(wchar_t c:s){require(c>=L'0'&&c<=L'9',"invalid frame limit");limit=limit*10+static_cast<unsigned>(c-L'0');}
  require(limit>=1&&limit<=600,"frame limit outside budget");
  return probe(local_mp4(argv[1]),format==L"p010",limit);
 }catch(const SeekFailure&){std::cerr<<"native seek rejected; explicit replay required\n";return 4;}
 catch(const CapabilityUnavailable& e){std::cerr<<e.stage<<"\n";return 5;}
 catch(const Failure& e){std::cerr<<e.stage<<" HRESULT=0x"<<std::hex<<static_cast<unsigned long>(e.hr)<<"\n";return 2;}
 catch(const std::exception& e){std::cerr<<e.what()<<"\n";return 3;}
}
