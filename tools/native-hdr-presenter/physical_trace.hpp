// Opt-in QPC instrumentation. A Present acknowledgement is not a displayed event.
// Files are unique per process and created only in an explicit local directory.
struct PhysicalTrace{
 HANDLE file=INVALID_HANDLE_VALUE;LARGE_INTEGER frequency{};
 DWORD pid=GetCurrentProcessId();uint64_t rows=0;
 explicit PhysicalTrace(){
  wchar_t path[32768];DWORD n=GetEnvironmentVariableW(L"EDIT_HDR_TRACE_DIR",path,32768);
  if(!n)return;
  require(n<32768,"trace path too long");
  std::wstring name=std::wstring(path)+L"\\present-"+std::to_wstring(pid)+L".csv";
  file=CreateFileW(name.c_str(),GENERIC_WRITE,FILE_SHARE_READ,nullptr,CREATE_NEW,FILE_ATTRIBUTE_NORMAL,nullptr);
  require(file!=INVALID_HANDLE_VALUE,"trace create-new failed");
  require(QueryPerformanceFrequency(&frequency)&&frequency.QuadPart>0,"QPC frequency");
  write("frame,pid,qpc_hz,qpc_begin,qpc_end,present_count,resident,dispatches_total,adapter_luid,adapter_vendor,adapter_device,monitor_token,bits_per_color,hdr_color_space,stats_hr,stats_present_count,stats_sync_qpc,width,height,swapchain_format\n");
 }
 ~PhysicalTrace(){if(file!=INVALID_HANDLE_VALUE)CloseHandle(file);}
 bool enabled()const{return file!=INVALID_HANDLE_VALUE;}
 static int64_t now(){LARGE_INTEGER q{};require(QueryPerformanceCounter(&q)!=0,"QPC");return q.QuadPart;}
 void write(const char* s){
  DWORD size=static_cast<DWORD>(std::strlen(s)),n=0;
  require(WriteFile(file,s,size,&n,nullptr)&&n==size,"trace write failed");
 }
 void record(uint64_t frame,int64_t begin,int64_t end,IDXGISwapChain3* swap,const DXGI_ADAPTER_DESC1& adapter,bool resident,uint64_t dispatches){
  if(!enabled())return;
  require(rows<1000000,"trace row limit");
  UINT count=0;check(swap->GetLastPresentCount(&count),"present count");
  DXGI_FRAME_STATISTICS stats{};HRESULT st=swap->GetFrameStatistics(&stats);
  ComPtr<IDXGIOutput> output;check(swap->GetContainingOutput(&output),"trace output");
  ComPtr<IDXGIOutput6> advanced;check(output.As(&advanced),"trace output6");DXGI_OUTPUT_DESC1 d{};check(advanced->GetDesc1(&d),"trace output description");
  // Hash the stable Windows display device name for this run, without exporting serial or paths.
  uint64_t monitor=14695981039346656037ull;for(auto c:d.DeviceName){if(!c)break;monitor=(monitor^uint64_t(c))*1099511628211ull;}
  DXGI_SWAP_CHAIN_DESC1 sd{};check(swap->GetDesc1(&sd),"trace swapchain description");
  char row[512];int len=std::snprintf(row,sizeof(row),"%llu,%lu,%lld,%lld,%lld,%u,%u,%llu,%08lx:%08lx,%u,%u,%016llx,%u,%u,%ld,%u,%lld,%u,%u,%u\n",
   static_cast<unsigned long long>(frame),pid,static_cast<long long>(frequency.QuadPart),static_cast<long long>(begin),static_cast<long long>(end),count,resident?1u:0u,
   static_cast<unsigned long long>(dispatches),static_cast<unsigned long>(adapter.AdapterLuid.HighPart),adapter.AdapterLuid.LowPart,adapter.VendorId,adapter.DeviceId,
   static_cast<unsigned long long>(monitor),d.BitsPerColor,static_cast<unsigned>(d.ColorSpace),static_cast<long>(st),SUCCEEDED(st)?stats.PresentCount:0u,SUCCEEDED(st)?static_cast<long long>(stats.SyncQPCTime.QuadPart):0ll,sd.Width,sd.Height,static_cast<unsigned>(sd.Format));
  require(len>0&&len<int(sizeof(row)),"trace format");write(row);++rows;
 }
};
