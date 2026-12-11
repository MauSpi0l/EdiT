// Private Windows Chromium CDP pipe launcher. Only inherited, explicitly
// listed handles; no listening socket, no user browser profile, no shell.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <string>
#include <vector>
#include <cstdio>
#include <cstdint>
#include <stdexcept>
static void require(bool ok,const char* what){if(!ok)throw std::runtime_error(std::string(what)+" Win32="+std::to_string(GetLastError()));}
struct Handle{HANDLE h=nullptr;explicit Handle(HANDLE v=nullptr):h(v){}~Handle(){if(h&&h!=INVALID_HANDLE_VALUE)CloseHandle(h);}Handle(const Handle&)=delete;Handle&operator=(const Handle&)=delete;};
static HANDLE duplicate(HANDLE h){HANDLE d=nullptr;require(DuplicateHandle(GetCurrentProcess(),h,GetCurrentProcess(),&d,0,TRUE,DUPLICATE_SAME_ACCESS)!=0,"duplicate pipe");return d;}
static std::wstring quote(const std::wstring& s){
 std::wstring out=L"\"";size_t slashes=0;
 for(wchar_t c:s){if(c==L'\\'){++slashes;continue;}if(c==L'"')out.append(slashes*2+1,L'\\');else out.append(slashes,L'\\');slashes=0;out+=c;}
 out.append(slashes*2,L'\\');return out+L"\"";
}
static std::wstring handle_id(HANDLE h){auto value=reinterpret_cast<uintptr_t>(h);require(value<=UINT32_MAX,"pipe handle range");return std::to_wstring(value);}
int wmain(int argc,wchar_t** argv){try{
 require(argc==3||argc==4,"usage: edit-chromium-pipe CHROME PRIVATE_PROFILE [--test-no-sandbox]");
 require(GetFileType(GetStdHandle(STD_INPUT_HANDLE))==FILE_TYPE_PIPE&&GetFileType(GetStdHandle(STD_OUTPUT_HANDLE))==FILE_TYPE_PIPE,"private parent pipes required");
 if(argc==4)require(std::wstring(argv[3])==L"--test-no-sandbox","unknown test flag");
 Handle reader(duplicate(GetStdHandle(STD_INPUT_HANDLE))),writer(duplicate(GetStdHandle(STD_OUTPUT_HANDLE))),log(duplicate(GetStdHandle(STD_ERROR_HANDLE)));
 SECURITY_ATTRIBUTES sa{sizeof(sa),nullptr,TRUE};
 Handle nul(CreateFileW(L"NUL",GENERIC_READ|GENERIC_WRITE,FILE_SHARE_READ|FILE_SHARE_WRITE,&sa,OPEN_EXISTING,0,nullptr));require(nul.h!=INVALID_HANDLE_VALUE,"NUL");
 Handle job(CreateJobObjectW(nullptr,nullptr));require(job.h!=nullptr,"browser job");
 JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};limits.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
 require(SetInformationJobObject(job.h,JobObjectExtendedLimitInformation,&limits,sizeof(limits))!=0,"browser job policy");
 STARTUPINFOEXW si{};si.StartupInfo.cb=sizeof(si);si.StartupInfo.dwFlags=STARTF_USESTDHANDLES;si.StartupInfo.hStdInput=nul.h;si.StartupInfo.hStdOutput=nul.h;si.StartupInfo.hStdError=log.h;
 SIZE_T n=0;InitializeProcThreadAttributeList(nullptr,1,0,&n);require(n>0,"attribute sizing");
 std::vector<unsigned char> storage(n);si.lpAttributeList=reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
 require(InitializeProcThreadAttributeList(si.lpAttributeList,1,0,&n)!=0,"attribute list");
 struct Attr{LPPROC_THREAD_ATTRIBUTE_LIST p;~Attr(){DeleteProcThreadAttributeList(p);}} attrs{si.lpAttributeList};
 HANDLE inherit[]={reader.h,writer.h,log.h,nul.h};require(UpdateProcThreadAttribute(si.lpAttributeList,0,PROC_THREAD_ATTRIBUTE_HANDLE_LIST,inherit,sizeof(inherit),nullptr,nullptr)!=0,"handle allowlist");
 std::wstring command=quote(argv[1])+L" --headless=new --disable-gpu --disable-background-networking --disable-component-update --disable-sync --disable-extensions --no-first-run --no-default-browser-check --no-proxy-server --host-resolver-rules="+quote(L"MAP * ~NOTFOUND")+L" --remote-debugging-pipe --remote-debugging-io-pipes="+handle_id(reader.h)+L","+handle_id(writer.h)+L" "+quote(std::wstring(L"--user-data-dir=")+argv[2]);
 if(argc==4)command+=L" --no-sandbox";command+=L" about:blank";
 PROCESS_INFORMATION pi{};require(CreateProcessW(argv[1],command.data(),nullptr,nullptr,TRUE,EXTENDED_STARTUPINFO_PRESENT|CREATE_SUSPENDED|CREATE_NO_WINDOW,nullptr,nullptr,&si.StartupInfo,&pi)!=0,"launch Chromium");
 Handle process(pi.hProcess),thread(pi.hThread);
 if(!AssignProcessToJobObject(job.h,process.h)){TerminateProcess(process.h,2);require(false,"assign Chromium job");}
 if(ResumeThread(thread.h)==DWORD(-1)){TerminateProcess(process.h,2);require(false,"resume Chromium");}
 // The helper owns only the job lifetime; Chrome owns the pipe endpoints.
 CloseHandle(reader.h);reader.h=nullptr;CloseHandle(writer.h);writer.h=nullptr;
 require(WaitForSingleObject(process.h,INFINITE)==WAIT_OBJECT_0,"wait Chromium");DWORD code=2;require(GetExitCodeProcess(process.h,&code)!=0,"Chromium exit");return code==0?0:2;
 }catch(const std::exception& e){std::fprintf(stderr,"EdiT Chromium pipe: %s\n",e.what());return 2;}}
