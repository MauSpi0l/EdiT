// WASAPI loopback capture on the default multimedia endpoint, for independent
// audio timing evidence. The endpoint timestamps are NOT WebAudio's clock.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <mmreg.h>
#include <ks.h>
#include <ksmedia.h>
#include <wrl/client.h>
#include <cstdint>
#include <cstring>
#include <cstdio>
#include <string>
#include <vector>
#include <stdexcept>
#include <chrono>
using Microsoft::WRL::ComPtr;
static void check(HRESULT hr,const char* msg){if(FAILED(hr))throw std::runtime_error(std::string(msg)+" HRESULT="+std::to_string(static_cast<unsigned long>(hr)));}
static void require(bool b,const char* msg){if(!b)throw std::runtime_error(msg);}
struct Handle{HANDLE h=INVALID_HANDLE_VALUE;explicit Handle(HANDLE p):h(p){}~Handle(){if(h!=INVALID_HANDLE_VALUE&&h)CloseHandle(h);}Handle(const Handle&)=delete;};
static void write(HANDLE h,const void* p,DWORD n){DWORD done=0;require(WriteFile(h,p,n,&done,nullptr)&&done==n,"evidence write");}
static void line(HANDLE h,const char* s){write(h,s,static_cast<DWORD>(strlen(s)));}
int wmain(int argc,wchar_t** argv){try{
 require(argc==3,"usage: edit-audio-evidence NEW_DIRECTORY SECONDS");
 const auto seconds=std::stoul(argv[2]);require(seconds>=1&&seconds<=1800,"capture seconds");
 const std::wstring dir=argv[1];require(CreateDirectoryW(dir.c_str(),nullptr)!=0,"new evidence directory required");
 Handle csv(CreateFileW((dir+L"\\packets.csv").c_str(),GENERIC_WRITE,FILE_SHARE_READ,nullptr,CREATE_NEW,0,nullptr));
 Handle pcm(CreateFileW((dir+L"\\audio.raw").c_str(),GENERIC_WRITE,FILE_SHARE_READ,nullptr,CREATE_NEW,0,nullptr));
 Handle meta(CreateFileW((dir+L"\\format.json").c_str(),GENERIC_WRITE,FILE_SHARE_READ,nullptr,CREATE_NEW,0,nullptr));
 require(csv.h!=INVALID_HANDLE_VALUE&&pcm.h!=INVALID_HANDLE_VALUE&&meta.h!=INVALID_HANDLE_VALUE,"open evidence files");
 check(CoInitializeEx(nullptr,COINIT_MULTITHREADED),"COM");struct Com{~Com(){CoUninitialize();}} com;
 ComPtr<IMMDeviceEnumerator> enumerator;check(CoCreateInstance(__uuidof(MMDeviceEnumerator),nullptr,CLSCTX_ALL,IID_PPV_ARGS(&enumerator)),"MMDeviceEnumerator");
 ComPtr<IMMDevice> endpoint;check(enumerator->GetDefaultAudioEndpoint(eRender,eMultimedia,&endpoint),"default playback endpoint");
 LPWSTR endpointId=nullptr;check(endpoint->GetId(&endpointId),"endpoint identity");uint64_t token=14695981039346656037ull;for(auto p=endpointId;*p;++p)token=(token^uint64_t(*p))*1099511628211ull;CoTaskMemFree(endpointId);
 ComPtr<IAudioClient> client;check(endpoint->Activate(__uuidof(IAudioClient),CLSCTX_ALL,nullptr,reinterpret_cast<void**>(client.GetAddressOf())),"activate audio endpoint");
 WAVEFORMATEX* fmt=nullptr;check(client->GetMixFormat(&fmt),"mix format");struct Format{WAVEFORMATEX* p;~Format(){CoTaskMemFree(p);}} format{fmt};
 bool floating=fmt->wFormatTag==WAVE_FORMAT_IEEE_FLOAT,integer=fmt->wFormatTag==WAVE_FORMAT_PCM;
 if(fmt->wFormatTag==WAVE_FORMAT_EXTENSIBLE&&fmt->cbSize>=22){auto e=reinterpret_cast<WAVEFORMATEXTENSIBLE*>(fmt);floating=IsEqualGUID(e->SubFormat,KSDATAFORMAT_SUBTYPE_IEEE_FLOAT);integer=IsEqualGUID(e->SubFormat,KSDATAFORMAT_SUBTYPE_PCM);}
 require((floating&&fmt->wBitsPerSample==32)||(integer&&fmt->wBitsPerSample==16),"only float32 or PCM16 endpoint formats supported");
 require(fmt->nChannels>=1&&fmt->nChannels<=8&&fmt->nSamplesPerSec>=32000&&fmt->nSamplesPerSec<=192000&&fmt->nBlockAlign==fmt->nChannels*(fmt->wBitsPerSample/8),"unsupported endpoint geometry");
 char description[512];std::snprintf(description,sizeof(description),"{\"scope\":\"WASAPI endpoint loopback not acoustic output\",\"sample_rate\":%lu,\"channels\":%u,\"sample_format\":\"%s\",\"block_align\":%u,\"endpoint_token\":\"%016llx\",\"qpc_units\":\"100ns\"}\n",fmt->nSamplesPerSec,fmt->nChannels,floating?"f32le":"s16le",fmt->nBlockAlign,static_cast<unsigned long long>(token));line(meta.h,description);
 check(client->Initialize(AUDCLNT_SHAREMODE_SHARED,AUDCLNT_STREAMFLAGS_LOOPBACK,1000000,0,fmt,nullptr),"loopback initialize");
 ComPtr<IAudioCaptureClient> capture;check(client->GetService(IID_PPV_ARGS(&capture)),"capture client");
 line(csv.h,"offset_frames,frames,device_position,qpc_100ns,flags\n");
 check(client->Start(),"start loopback");uint64_t offset=0,discontinuities=0,timestampErrors=0;std::vector<BYTE> zeros;const auto until=std::chrono::steady_clock::now()+std::chrono::seconds(seconds);
 while(std::chrono::steady_clock::now()<until){
  UINT32 count=0;check(capture->GetNextPacketSize(&count),"packet size");
  while(count){
   BYTE* data=nullptr;UINT32 frames=0;DWORD flags=0;UINT64 position=0,qpc=0;
   check(capture->GetBuffer(&data,&frames,&flags,&position,&qpc),"capture buffer");
   require(frames>0&&frames<=fmt->nSamplesPerSec,"invalid audio packet");
   DWORD size=frames*fmt->nBlockAlign;if(flags&AUDCLNT_BUFFERFLAGS_SILENT){zeros.assign(size,0);data=zeros.data();}
   require(data!=nullptr,"null audio packet");write(pcm.h,data,size);
   if(flags&AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY)++discontinuities;if(flags&AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR)++timestampErrors;
   char row[256];std::snprintf(row,sizeof(row),"%llu,%u,%llu,%llu,%lu\n",static_cast<unsigned long long>(offset),frames,static_cast<unsigned long long>(position),static_cast<unsigned long long>(qpc),flags);line(csv.h,row);offset+=frames;
   check(capture->ReleaseBuffer(frames),"release capture buffer");check(capture->GetNextPacketSize(&count),"next packet");
  }
  Sleep(2);
 }
 check(client->Stop(),"stop capture");
 Handle done(CreateFileW((dir+L"\\complete.json").c_str(),GENERIC_WRITE,FILE_SHARE_READ,nullptr,CREATE_NEW,0,nullptr));require(done.h!=INVALID_HANDLE_VALUE,"completion file");
 char result[256];std::snprintf(result,sizeof(result),"{\"frames\":%llu,\"discontinuities\":%llu,\"timestamp_errors\":%llu}\n",static_cast<unsigned long long>(offset),static_cast<unsigned long long>(discontinuities),static_cast<unsigned long long>(timestampErrors));line(done.h,result);
 return offset&&timestampErrors==0?0:2;
 }catch(const std::exception& e){std::fprintf(stderr,"%s\n",e.what());return 2;}}
