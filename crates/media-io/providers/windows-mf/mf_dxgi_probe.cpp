// Experimental Windows SDK qualification; no production substitution.
#include <windows.h>
#include <d3d11.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <wrl/client.h>
#include <iostream>
#include <string>
#include <cwchar>
using Microsoft::WRL::ComPtr;
struct Failure{const char* stage;HRESULT hr;};
static void check(HRESULT hr,const char* stage){if(FAILED(hr))throw Failure{stage,hr};}
struct Runtime{
 Runtime(){check(CoInitializeEx(nullptr,COINIT_MULTITHREADED),"COM");HRESULT hr=MFStartup(MF_VERSION,MFSTARTUP_FULL);if(FAILED(hr)){CoUninitialize();throw Failure{"MFStartup",hr};}}
 ~Runtime(){MFShutdown();CoUninitialize();}
};
static void probe(const wchar_t* path,unsigned count){
 Runtime runtime;
 ComPtr<ID3D11Device> device;ComPtr<ID3D11DeviceContext> context;D3D_FEATURE_LEVEL feature{};
 check(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,D3D11_CREATE_DEVICE_BGRA_SUPPORT|D3D11_CREATE_DEVICE_VIDEO_SUPPORT,nullptr,0,D3D11_SDK_VERSION,device.GetAddressOf(),&feature,context.GetAddressOf()),"D3D11 hardware device");
 UINT token=0;ComPtr<IMFDXGIDeviceManager> manager;
 check(MFCreateDXGIDeviceManager(&token,manager.GetAddressOf()),"DXGI manager");
 check(manager->ResetDevice(device.Get(),token),"DXGI reset");
 ComPtr<IMFAttributes> attr;check(MFCreateAttributes(attr.GetAddressOf(),5),"attributes");
 check(attr->SetUnknown(MF_SOURCE_READER_D3D_MANAGER,manager.Get()),"bind DXGI manager");
 check(attr->SetUINT32(MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,TRUE),"hardware MFT");
 // Hardware MFT enablement is portable; the hardware-only policy requires Windows 11 25H2 SDK/runtime.
 // A DXGI surface by itself does NOT prove hardware decode.
 check(attr->SetUINT32(MF_SOURCE_READER_DISABLE_DXVA,FALSE),"enable DXVA");
 check(attr->SetUINT32(MF_READWRITE_D3D_OPTIONAL,FALSE),"require D3D manager");
 ComPtr<IMFSourceReader> reader;check(MFCreateSourceReaderFromURL(path,attr.Get(),reader.GetAddressOf()),"SourceReader");
 check(reader->SetStreamSelection(static_cast<DWORD>(MF_SOURCE_READER_ALL_STREAMS),FALSE),"deselect");
 check(reader->SetStreamSelection(static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM),TRUE),"video");
 ComPtr<IMFMediaType> type;check(MFCreateMediaType(type.GetAddressOf()),"type");
 check(type->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Video),"major");
 check(type->SetGUID(MF_MT_SUBTYPE,MFVideoFormat_NV12),"NV12");
 check(reader->SetCurrentMediaType(static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM),nullptr,type.Get()),"negotiate");
 unsigned got=0;LONGLONG previous=0;UINT width=0,height=0;std::string rows;
 for(unsigned tries=0;tries<count*4+32&&got<count;++tries){
  DWORD stream=0,flags=0;LONGLONG pts=0;ComPtr<IMFSample> sample;
  check(reader->ReadSample(static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM),0,&stream,&flags,&pts,sample.GetAddressOf()),"ReadSample");
  if(flags&(MF_SOURCE_READERF_ERROR|MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED|MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED))throw Failure{"stream changed",E_FAIL};
  if(flags&MF_SOURCE_READERF_ENDOFSTREAM)break;
  if(!sample)continue;
  if(got&&pts<=previous)throw Failure{"nonmonotonic PTS",E_FAIL};
  previous=pts;DWORD buffers=0;check(sample->GetBufferCount(&buffers),"buffers");
  if(buffers!=1)throw Failure{"expected one DXGI buffer",E_FAIL};
  ComPtr<IMFMediaBuffer> buffer;check(sample->GetBufferByIndex(0,buffer.GetAddressOf()),"buffer");
  ComPtr<IMFDXGIBuffer> dxgi;check(buffer.As(&dxgi),"DXGI buffer required");
  ComPtr<ID3D11Texture2D> texture;check(dxgi->GetResource(IID_PPV_ARGS(texture.GetAddressOf())),"texture");
  D3D11_TEXTURE2D_DESC desc{};texture->GetDesc(&desc);
  if(desc.Format!=DXGI_FORMAT_NV12||!desc.Width||!desc.Height||(got&&(width!=desc.Width||height!=desc.Height)))throw Failure{"surface geometry",E_FAIL};
  width=desc.Width;height=desc.Height;UINT index=0;check(dxgi->GetSubresourceIndex(&index),"subresource");
  if(got)rows+=',';rows+="{\"pts_100ns\":"+std::to_string(pts)+",\"subresource\":"+std::to_string(index)+"}";++got;
 }
 if(got!=count)throw Failure{"insufficient frames",E_FAIL};
 std::cout<<"{\"schema\":1,\"provider\":\"mf_source_reader_d3d11_nv12\",\"dxgi_surface_verified\":true,\"hardware_decode_proven\":false,\"physical_certified\":false,\"frames\":"<<got<<",\"surface_width\":"<<width<<",\"surface_height\":"<<height<<",\"feature_level\":"<<static_cast<unsigned>(feature)<<",\"samples\":["<<rows<<"]}\n";
}
int wmain(int argc,wchar_t** argv){
 if(argc==2&&std::wstring(argv[1])==L"--help"){std::cout<<"mf-dxgi-probe SOURCE FRAMES (1..300)\n";return 0;}
 if(argc!=3)return 2;wchar_t* end=nullptr;unsigned long n=std::wcstoul(argv[2],&end,10);if(!end||*end||n<1||n>300)return 2;
 DWORD attrs=GetFileAttributesW(argv[1]);if(attrs==INVALID_FILE_ATTRIBUTES||(attrs&(FILE_ATTRIBUTE_DIRECTORY|FILE_ATTRIBUTE_REPARSE_POINT)))return 2;
 try{probe(argv[1],static_cast<unsigned>(n));return 0;}catch(const Failure& f){std::cerr<<f.stage<<" HRESULT=0x"<<std::hex<<static_cast<unsigned long>(f.hr)<<"\n";return 1;}catch(...){return 1;}
}
