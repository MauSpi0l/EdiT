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
struct SeekFailure{};
struct CapabilityUnavailable{const char* stage;};
static void ck(HRESULT hr,const char* stage){if(FAILED(hr))throw Failure{stage,hr};}
struct Apartment {
 Apartment(){ck(CoInitializeEx(nullptr,COINIT_MULTITHREADED),"CoInitializeEx");}
 ~Apartment(){CoUninitialize();}
};
struct MediaFoundation {
 MediaFoundation(){ck(MFStartup(MF_VERSION,MFSTARTUP_FULL),"MFStartup");}
 ~MediaFoundation(){MFShutdown();}
};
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
static void emit_attr(IMFAttributes* a,const GUID& key,const char* name){
 UINT32 v=0;std::cout<<",\""<<name<<"\":";
 if(SUCCEEDED(a->GetUINT32(key,&v)))std::cout<<v;else std::cout<<"null";
}
static void emit_color(IMFAttributes* a){
 emit_attr(a,MF_MT_VIDEO_PRIMARIES,"primaries");emit_attr(a,MF_MT_TRANSFER_FUNCTION,"transfer");
 emit_attr(a,MF_MT_YUV_MATRIX,"matrix");emit_attr(a,MF_MT_VIDEO_NOMINAL_RANGE,"range");
 emit_attr(a,MF_MT_VIDEO_CHROMA_SITING,"chroma_siting");
}
#include "plane_bridge.hpp"
#include "color_fixture.hpp"
struct Request{unsigned ordinal;bool seek;LONGLONG pts;};
struct Plan{unsigned signal=0,full=0;std::vector<Request> frames;std::wstring reference;};
static Plan read_plan(const wchar_t* path){
 std::ifstream f{std::filesystem::path(path)};std::string magic;
 Plan p;unsigned n=0;
 unsigned qualify=0;
 require(bool(f>>magic>>p.signal>>p.full>>n>>qualify)&&magic=="R12P2"&&p.signal<=2&&p.full<=1&&n>=1&&n<=600&&qualify<=1,"invalid session plan");
 if(qualify){require(n<=8,"reference frame budget");p.reference=std::wstring(path)+L".yuv";}
 for(unsigned i=0;i<n;i++){unsigned ordinal=0,seek=0;LONGLONG pts=0;
  require(bool(f>>ordinal>>seek>>pts)&&seek<=1&&pts>=0&&ordinal<216000,"invalid frame request");
  require(i==0?(seek==0&&ordinal==0):(seek!=0||ordinal==p.frames.back().ordinal+1),"noncontiguous session plan");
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
}
static bool pts_match(LONGLONG actual,LONGLONG expected){
 return actual==expected||(expected>0&&actual==expected-1)||(expected<(std::numeric_limits<LONGLONG>::max)()&&actual==expected+1);
}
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
 ComPtr<IMFAttributes> attrs;ck(MFCreateAttributes(&attrs,4),"MFCreateAttributes");
 ck(attrs->SetUnknown(MF_SOURCE_READER_D3D_MANAGER,manager.Get()),"D3D manager attribute");
 ck(attrs->SetUINT32(MF_SOURCE_READER_DISABLE_DXVA,FALSE),"enable DXVA");
 // DXVA is independent of hardware MFT enumeration. Do not combine
 // MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS with DISABLE_CONVERTERS.
 ck(attrs->SetUINT32(MF_READWRITE_DISABLE_CONVERTERS,TRUE),"disable converters");
 ComPtr<IMFSourceReader> reader;
 ck(MFCreateSourceReaderFromURL(path.c_str(),attrs.Get(),&reader),"open MP4");
 const DWORD video=MF_SOURCE_READER_FIRST_VIDEO_STREAM;
 ck(reader->SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS,FALSE),"disable streams");
 ck(reader->SetStreamSelection(video,TRUE),"select first video");
 ComPtr<IMFMediaType> native;
 ck(reader->GetNativeMediaType(video,0,&native),"native media type");
 GUID codec{};ck(native->GetGUID(MF_MT_SUBTYPE,&codec),"compressed subtype");
 const bool hevc=codec==MFVideoFormat_HEVC;
 require(hevc||codec==MFVideoFormat_H264,"unsupported compressed subtype");
 UINT32 profile=0;ck(native->GetUINT32(MF_MT_MPEG2_PROFILE,&profile),"source codec profile");
 require(required_profile(hevc,ten,profile)!=0,"source profile/output depth mismatch");
 UINT32 w=0,h=0;ck(MFGetAttributeSize(native.Get(),MF_MT_FRAME_SIZE,&w,&h),"native geometry");
 require(valid_geometry(w,h),"source geometry outside R12 budget");
 UINT32 interlace=0;
 ck(native->GetUINT32(MF_MT_INTERLACE_MODE,&interlace),"source interlace mode");
 require(interlace==MFVideoInterlace_Progressive,"progressive video required");
 UINT32 sar_n=0,sar_d=0;
 if(SUCCEEDED(MFGetAttributeRatio(native.Get(),MF_MT_PIXEL_ASPECT_RATIO,&sar_n,&sar_d)))
   require(sar_n!=0&&sar_n==sar_d,"non-square SAR");
 const GUID fmt=ten?MFVideoFormat_P010:MFVideoFormat_NV12;
 const DXGI_FORMAT dxformat=ten?DXGI_FORMAT_P010:DXGI_FORMAT_NV12;
 // Query the actual adapter's video decoder profiles and supported output
 // formats. Do not infer codec support from vendor names or OS version.
 ComPtr<ID3D11VideoDevice> videoDevice;
 if(FAILED(dev.As(&videoDevice)))throw CapabilityUnavailable{"D3D11 video device unavailable"};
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
 ComPtr<IMFMediaType> current;ck(reader->GetCurrentMediaType(video,&current),"current output");
 GUID actual{};ck(current->GetGUID(MF_MT_SUBTYPE,&actual),"actual output subtype");
 require(actual==fmt,"decoder output subtype mismatch");
 UINT32 ow=0,oh=0;ck(MFGetAttributeSize(current.Get(),MF_MT_FRAME_SIZE,&ow,&oh),"output geometry");
 require(ow==w&&oh==h,"output geometry changed");
 std::unique_ptr<PlaneBridge> bridge;std::ifstream reference;
 if(plan&&!plan->reference.empty()){reference.open(std::filesystem::path(plan->reference),std::ios::binary);require(bool(reference),"reference file unavailable");}
 if(plan){color_contract(native.Get(),current.Get(),*plan,ten,w,h);bridge=std::make_unique<PlaneBridge>(dev.Get(),ctx.Get(),w,h,ten,plan->signal,plan->full!=0);}
 ComPtr<IUnknown> identity;ck(dev.As(&identity),"device identity");
 LARGE_INTEGER frequency{};require(QueryPerformanceFrequency(&frequency)!=0&&frequency.QuadPart>0,"QPC unavailable");
 std::cout<<"{\"kind\":\"header\",\"schema\":1,\"codec\":\""<<(hevc?"hevc":"h264")<<"\",\"profile\":"<<profile
 <<",\"format\":\""<<(ten?"p010":"nv12")<<"\",\"width\":"<<w<<",\"height\":"<<h
 <<",\"adapter_luid_high\":"<<adapter.AdapterLuid.HighPart<<",\"adapter_luid_low\":"<<adapter.AdapterLuid.LowPart
 <<",\"vendor_id\":"<<adapter.VendorId<<",\"device_id\":"<<adapter.DeviceId<<",\"qpc_frequency\":"<<frequency.QuadPart
 <<",\"native_color\":{";std::cout<<"\"observed\":true";emit_color(native.Get());
 std::cout<<"},\"output_color\":{\"observed\":true";emit_color(current.Get());
 std::cout<<"},\"physical\":\"NOT_MEASURED\"}\n";
 LARGE_INTEGER sessionStart{};QueryPerformanceCounter(&sessionStart);
 unsigned count=0;LONGLONG prev=(std::numeric_limits<LONGLONG>::min)();
 DWORD actual_stream=0;bool eos=false;
 while(count<limit){
   LARGE_INTEGER requestStart{},composed{},composeStart{};QueryPerformanceCounter(&requestStart);
   if(plan&&plan->frames[count].seek){
    PROPVARIANT at{};at.vt=VT_I8;at.hVal.QuadPart=plan->frames[count].pts;
    if(FAILED(reader->SetCurrentPosition(GUID_NULL,at)))throw SeekFailure{};prev=(std::numeric_limits<LONGLONG>::min)();
   }
   DWORD stream=0,flags=0;LONGLONG pts=0;ComPtr<IMFSample> sample;
   LARGE_INTEGER start{},end{};QueryPerformanceCounter(&start);
   ck(reader->ReadSample(video,0,&stream,&flags,&pts,&sample),"ReadSample");
   QueryPerformanceCounter(&end);
   if(flags==MF_SOURCE_READERF_ENDOFSTREAM&&!sample){require(!plan,"premature session EOS");eos=true;break;}
   require(flags==0&&sample,"unexpected stream flag/type change/missing sample");
   if(count==0)actual_stream=stream;else require(stream==actual_stream,"stream identity changed");
   LONGLONG st=0;ck(sample->GetSampleTime(&st),"sample timestamp");
   require(st==pts&&pts>prev,"nonmonotonic or mismatched PTS");prev=pts;
   if(plan&&!pts_match(pts,plan->frames[count].pts)){
    if(plan->frames[count].seek)throw SeekFailure{};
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
   std::array<UINT,8> audit{};
   QueryPerformanceCounter(&composeStart);
   if(bridge)audit=bridge->compose(texture.Get(),sub,count);
   QueryPerformanceCounter(&composed);
   if(bridge&&reference.is_open())bridge->compare_reference(reference);
   DXGI_QUERY_VIDEO_MEMORY_INFO info{};
   bool memoryOk=memory&&SUCCEEDED(memory->QueryVideoMemoryInfo(0,DXGI_MEMORY_SEGMENT_GROUP_LOCAL,&info));
   std::cout<<"{\"kind\":\"frame\",\"ordinal\":"<<(plan?plan->frames[count].ordinal:count)<<",\"pts_100ns\":"<<pts
   <<",\"subresource\":"<<sub<<",\"array_size\":"<<desc.ArraySize<<",\"texture_width\":"<<desc.Width
   <<",\"texture_height\":"<<desc.Height<<",\"read_qpc_ticks\":"<<(end.QuadPart-start.QuadPart)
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
  if(argc==3&&std::wstring(argv[1])==L"--color-fixture")return color_fixture(argv[2]);
  if(argc==5&&std::wstring(argv[1])==L"--plan"){
   std::wstring fmt=argv[3];require(fmt==L"nv12"||fmt==L"p010","invalid requested format");
   auto plan=read_plan(argv[4]);return probe(local_mp4(argv[2]),fmt==L"p010",static_cast<unsigned>(plan.frames.size()),&plan);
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
