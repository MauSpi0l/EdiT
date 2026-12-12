#pragma once
// Included by main.cpp after the checked D3D11 and pipe helpers.
// One D3D11 device owns blend buffers, PQ textures and the DXGI swapchain.
#include <d3dcompiler.h>
#include <array>
#include <cmath>
#include <chrono>
#include <memory>
static const char* resident_hlsl=R"HLSL(
cbuffer Tile : register(b0) { uint tw, th, ox, oy; uint op; float knee, peak, pad; float4 solid; };
StructuredBuffer<float4> layer : register(t0);
RWStructuredBuffer<float4> accum : register(u0);
float ramp(float v){float t=saturate(v);return t*t*(3-2*t);}
float4 affine_grade(float4 b,float2 uv){
 float scale=layer[8].y;float3 x=b.rgb/scale;float l=dot(x,layer[3].rgb);float4 inf=layer[4];float w=layer[3].w;float ev=log2(max(l,1e-30))-log2(.18);
 if(inf.x==1)w*=ramp((ev-inf.y+inf.w)/inf.w)*ramp((inf.z+inf.w-ev)/inf.w);
 if(inf.x==2)w*=1-ramp((ev-inf.y+inf.w)/inf.w);
 if(inf.x==3)w*=ramp((ev-inf.y)/inf.w);
 float4 r=layer[5];if(r.z>=0){float d=min(min(uv.x-r.x,r.x+r.z-uv.x),min(uv.y-r.y,r.y+r.w-uv.y));w*=ramp(d/.02);}
 float4 k=layer[6];if(k.z>=0){float2 d=max(max(k.xy-uv,uv-k.xy-k.zw),0);w*=ramp(length(d)/.02);}
 float4 c=layer[7];if(c.w>=0)w*=ramp((length(x-c.rgb)-c.w)/.02);
 if(layer[8].x>0)w*=ramp((.5-l)/.1);if(w==0)return b;
 float4 q=float4(x,1);float3 y=float3(dot(layer[0],q),dot(layer[1],q),dot(layer[2],q));return float4((x*(1-w)+y*w)*scale,b.a);
}
float scene_curve(float x,uint count,uint extra){
 float4 first=layer[1],last=layer[1+2*(count-1)];
 if(x<first.x)return extra==1?first.z:first.z+(x-first.x)*layer[2].y/(first.y-first.x);
 if(x>last.y){float4 c=layer[2+2*(count-1)];return extra==1?last.w:last.w+(x-last.y)*(c.y+2*c.z+3*c.w)/(last.y-last.x);}
 if(x==last.y)return last.w;
 uint lo=0,hi=count;[loop]while(lo<hi){uint mid=(lo+hi)/2;if(x>=layer[1+2*mid].y)lo=mid+1;else hi=mid;}
 uint i=min(lo,count-1);float4 b=layer[1+2*i],c=layer[2+2*i];float t=(x-b.x)/(b.y-b.x);return ((c.w*t+c.z)*t+c.y)*t+c.x;
}
[numthreads(64,1,1)]
void cs(uint3 id:SV_DispatchThreadID) {
 uint i=id.x;
 if(i>=tw*th)return;
 if(op==0){accum[i]=float4(0,0,0,1);return;}
 float4 d=accum[i];
 if(op==5){float2 uv=float2((ox+i%tw+.5)/solid.x,(oy+i/tw+.5)/solid.y);accum[i]=affine_grade(d,uv);return;}
 if(op==3){d.rgb=d.rgb*(1-solid.y)+(d.rgb*solid.x)*solid.y;accum[i]=d;return;}
 if(op==4){uint axis=(uint)solid.x,extra=(uint)solid.y,count=(uint)pad;float amount=solid.z,scale=solid.w;float3 x=d.rgb/scale,y=x;
  if(axis==0)y=float3(scene_curve(x.x,count,extra),scene_curve(x.y,count,extra),scene_curve(x.z,count,extra));
  else if(axis==1)y.x=scene_curve(x.x,count,extra);else if(axis==2)y.y=scene_curve(x.y,count,extra);else if(axis==3)y.z=scene_curve(x.z,count,extra);
  else{float l=dot(x,layer[0].rgb);y=x+scene_curve(l,count,extra)-l;}
  d.rgb=(x*(1-amount)+y*amount)*scale;accum[i]=d;return;}
 float4 s=op==2?solid:layer[i];
 if(s.a>0)accum[i]=s+d*(1-s.a);
}
StructuredBuffer<float4> light : register(t1);
float4 vs(uint i:SV_VertexID):SV_Position {
 return float4(i==2?3:-1,i==1?-3:1,0,1);
}
float pq(float n) {
 const float m1=2610.0/16384.0,m2=2523.0/32.0;
 float p=pow(saturate(n/10000.0),m1);
 return pow((3424.0/4096.0+(2413.0/128.0)*p)/(1+(2392.0/128.0)*p),m2);
}
float4 ps(float4 pos:SV_Position):SV_Target {
 uint2 xy=uint2(pos.xy)-uint2(ox,oy);
 float3 n=max(light[xy.y*tw+xy.x].rgb,0)*10000.0;
 float y=dot(n,float3(.2627,.678,.0593));
 float d=max(y-knee,0),mapped=y<=knee?y:knee+(peak-knee)*d/(peak-knee+d);
 float scale=y>1e-9?mapped/y:1;
 float m=max(n.r,max(n.g,n.b)); if(m>0)scale=min(scale,peak/m);
 n*=scale;
 return float4(pq(n.r),pq(n.g),pq(n.b),1);
}
// Fixed-size sample grid of the *finished* PQ10 texture, not linear tiles.
Texture2D<float4> scopeInput : register(t2);
RWStructuredBuffer<uint> scopeWords : register(u1);
[numthreads(8,8,1)]
void scope_cs(uint3 id:SV_DispatchThreadID) {
 if(id.x>=64||id.y>=36)return;
 uint w,h;scopeInput.GetDimensions(w,h);
 uint2 xy=uint2(min(w-1,(2*id.x+1)*w/128),min(h-1,(2*id.y+1)*h/72));
 uint4 q=(uint4)round(saturate(scopeInput.Load(int3(xy,0)))*float4(1023,1023,1023,3));
 scopeWords[id.y*64+id.x]=q.x|(q.y<<10)|(q.z<<20)|(q.w<<30);
}

// All-pixel Y reduction, independent of the sparse spatial trace.
// One 64x64 tile per group; shared bins avoid per-pixel global atomics.
StructuredBuffer<float> scopePqLut : register(t3);
groupshared uint scopeHist[256];
groupshared uint scopeMax;
[numthreads(16,16,1)]
void scope_reduce(uint3 group:SV_GroupID,uint3 local:SV_GroupThreadID,uint index:SV_GroupIndex){
 scopeHist[index]=0;if(index==0)scopeMax=0;
 GroupMemoryBarrierWithGroupSync();
 uint w,h;scopeInput.GetDimensions(w,h);
 uint2 base=group.xy*64+local.xy;
 for(uint y=0;y<4;y++)for(uint x=0;x<4;x++){
  uint2 p=base+uint2(x*16,y*16);
  if(p.x<w&&p.y<h){
   uint3 q=(uint3)round(saturate(scopeInput.Load(int3(p,0)).rgb)*1023.0);
   float Y=dot(float3(scopePqLut[q.x],scopePqLut[q.y],scopePqLut[q.z]),float3(.2627,.6780,.0593));
   uint bin=min(255u,(uint)floor(log2(1.0+max(0.0,Y))*(256.0/13.28785664184)));
   InterlockedAdd(scopeHist[bin],1);InterlockedMax(scopeMax,asuint(max(0.0,Y)));
  }
 }
 GroupMemoryBarrierWithGroupSync();
 if(scopeHist[index])InterlockedAdd(scopeWords[2304+index],scopeHist[index]);
 if(index==0)InterlockedMax(scopeWords[2560],scopeMax);
}
)HLSL";
class ResidentGpu {
 struct Params { UINT w,h,x,y,op; float knee,peak,pad; float solid[4]; };
 static_assert(sizeof(Params)==48,"constant buffer");
 struct Slot { ComPtr<ID3D11Texture2D> tex; ComPtr<ID3D11RenderTargetView> rtv; ComPtr<ID3D11ShaderResourceView> srv; uint64_t frame=0; bool valid=false; };
 ID3D11Device* dev; ID3D11DeviceContext* ctx; UINT w,h,cap;
 std::vector<Slot> slots;
 ComPtr<ID3D11Buffer> src,acc,params;
 ComPtr<ID3D11ShaderResourceView> srcView,accView;
 ComPtr<ID3D11UnorderedAccessView> accUav;
 ComPtr<ID3D11ComputeShader> cs; ComPtr<ID3D11VertexShader> vs; ComPtr<ID3D11PixelShader> ps;
 ComPtr<ID3D11Query> fence; ComPtr<ID3D11RasterizerState> raster;
 ComPtr<ID3D11ComputeShader> scopeCs,scopeReduce; ComPtr<ID3D11Buffer> scopeBuffer,scopeStage,scopeLut; ComPtr<ID3D11UnorderedAccessView> scopeUav; ComPtr<ID3D11ShaderResourceView> scopeLutView;
 bool scopePending=false;uint64_t scopeFrame=0;
 ComPtr<ID3D11Query> scopeDisjoint,scopeStart,scopeEnd;
 uint64_t scopeCompileUs=0,scopeIssueUs=0;UINT scopeKind=0;
 static uint64_t scope_us(std::chrono::steady_clock::time_point t){return uint64_t(std::chrono::duration_cast<std::chrono::microseconds>(std::chrono::steady_clock::now()-t).count());}
 Params p{}; UINT slot=0,nextX=0,nextY=0,rowHeight=0,layers=0; bool building=false,tile=false;
 uint64_t frame=0;
 static ComPtr<ID3DBlob> compile(const char* entry,const char* target){
  ComPtr<ID3DBlob> blob,errors;HRESULT hr=D3DCompile(resident_hlsl,std::strlen(resident_hlsl),nullptr,nullptr,nullptr,entry,target,D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_IEEE_STRICTNESS|D3DCOMPILE_OPTIMIZATION_LEVEL3,0,&blob,&errors);
  if(FAILED(hr)&&errors)std::fprintf(stderr,"%.*s\n",int(errors->GetBufferSize()),static_cast<const char*>(errors->GetBufferPointer()));
  check(hr,entry);return blob;
 }
 void buffer(ComPtr<ID3D11Buffer>& b,UINT bytes,UINT bind,bool structured){
  D3D11_BUFFER_DESC d{};d.ByteWidth=bytes;d.Usage=D3D11_USAGE_DEFAULT;d.BindFlags=bind;
  if(structured){d.MiscFlags=D3D11_RESOURCE_MISC_BUFFER_STRUCTURED;d.StructureByteStride=16;}
  check(dev->CreateBuffer(&d,nullptr,&b),"resident buffer");
 }
 void dispatch(UINT op,ID3D11ShaderResourceView* external=nullptr){
  p.op=op;ctx->UpdateSubresource(params.Get(),0,nullptr,&p,0,0);
  ID3D11Buffer* cb=params.Get();ID3D11ShaderResourceView* sv=external?external:srcView.Get();ID3D11UnorderedAccessView* uv=accUav.Get();
  ctx->CSSetShader(cs.Get(),nullptr,0);ctx->CSSetConstantBuffers(0,1,&cb);ctx->CSSetShaderResources(0,1,&sv);ctx->CSSetUnorderedAccessViews(0,1,&uv,nullptr);
  ctx->Dispatch((p.w*p.h+63)/64,1,1);
  ID3D11UnorderedAccessView* noUav=nullptr;ID3D11ShaderResourceView* noSrv=nullptr;
  ctx->CSSetUnorderedAccessViews(0,1,&noUav,nullptr);ctx->CSSetShaderResources(0,1,&noSrv);
 }
 void ensure_slot(UINT i){
  if(slots[i].tex)return;
  D3D11_TEXTURE2D_DESC d{};d.Width=w;d.Height=h;d.MipLevels=1;d.ArraySize=1;d.Format=DXGI_FORMAT_R10G10B10A2_UNORM;d.SampleDesc.Count=1;d.Usage=D3D11_USAGE_DEFAULT;d.BindFlags=D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE;
  check(dev->CreateTexture2D(&d,nullptr,&slots[i].tex),"resident PQ texture");
  check(dev->CreateRenderTargetView(slots[i].tex.Get(),nullptr,&slots[i].rtv),"resident PQ RTV");
 }
public:
 ResidentGpu(ID3D11Device* d,ID3D11DeviceContext* c,UINT width,UINT height,UINT count):dev(d),ctx(c),w(width),h(height),cap(std::min(w,512u)*std::min(h,512u)),slots(count){
  require(count>=1&&count<=16&&uint64_t(w)*h*4*count<=64ull*1024*1024,"resident texture budget");
  require(dev->GetFeatureLevel()>=D3D_FEATURE_LEVEL_11_0,"resident requires feature level 11");
  auto a=compile("cs","cs_5_0"),b=compile("vs","vs_5_0"),z=compile("ps","ps_5_0");
  check(dev->CreateComputeShader(a->GetBufferPointer(),a->GetBufferSize(),nullptr,&cs),"resident CS");
  check(dev->CreateVertexShader(b->GetBufferPointer(),b->GetBufferSize(),nullptr,&vs),"resident VS");
  check(dev->CreatePixelShader(z->GetBufferPointer(),z->GetBufferSize(),nullptr,&ps),"resident PS");
  buffer(src,cap*16,D3D11_BIND_SHADER_RESOURCE,true);
  buffer(acc,cap*16,D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_UNORDERED_ACCESS,true);
  buffer(params,sizeof(Params),D3D11_BIND_CONSTANT_BUFFER,false);
  D3D11_SHADER_RESOURCE_VIEW_DESC sd{};sd.Format=DXGI_FORMAT_UNKNOWN;sd.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;sd.Buffer.NumElements=cap;
  check(dev->CreateShaderResourceView(src.Get(),&sd,&srcView),"resident layer SRV");
  check(dev->CreateShaderResourceView(acc.Get(),&sd,&accView),"resident accumulator SRV");
  D3D11_UNORDERED_ACCESS_VIEW_DESC ud{};ud.Format=DXGI_FORMAT_UNKNOWN;ud.ViewDimension=D3D11_UAV_DIMENSION_BUFFER;ud.Buffer.NumElements=cap;
  check(dev->CreateUnorderedAccessView(acc.Get(),&ud,&accUav),"resident accumulator UAV");
  D3D11_RASTERIZER_DESC rd{};rd.FillMode=D3D11_FILL_SOLID;rd.CullMode=D3D11_CULL_NONE;rd.DepthClipEnable=TRUE;
  check(dev->CreateRasterizerState(&rd,&raster),"resident raster");
  D3D11_QUERY_DESC q{};q.Query=D3D11_QUERY_EVENT;check(dev->CreateQuery(&q,&fence),"resident fence");
 }
 void begin(UINT i,uint64_t id,float knee=400,float peak=1000){
  require(!building&&i<slots.size()&&std::isfinite(knee)&&std::isfinite(peak)&&knee>=0&&peak>knee&&peak<=4000,"resident begin");
  ensure_slot(i);slot=i;frame=id;slots[i].valid=false;nextX=nextY=rowHeight=0;building=true;p.knee=knee;p.peak=peak;
 }
 void begin_tile(UINT x,UINT y,UINT tw,UINT th){
  require(building&&!tile&&x==nextX&&y==nextY&&tw&&th&&tw<=512&&th<=512&&tw<=w-x&&th<=h-y&&uint64_t(tw)*th<=cap,"resident tile geometry/order");
  if(x==0)rowHeight=th;else require(th==rowHeight,"resident tile row mismatch");
  p.w=tw;p.h=th;p.x=x;p.y=y;layers=0;tile=true;dispatch(0);
 }
 UINT layer_bytes()const{require(tile,"resident tile absent");return p.w*p.h*16;}
 void layer(const void* pixels,UINT bytes){
  require(tile&&bytes==layer_bytes()&&layers<256,"resident layer size/count");
  D3D11_BOX box{0,0,0,bytes,1,1};ctx->UpdateSubresource(src.Get(),0,&box,pixels,0,0);dispatch(1);++layers;
 }
 // Internal same-device producer, exact float4 layout and tile extent required.
 void layer_view(ID3D11ShaderResourceView* view){
  require(tile&&view&&layers<256,"resident GPU layer state");
  D3D11_SHADER_RESOURCE_VIEW_DESC sd{};view->GetDesc(&sd);
  require(sd.ViewDimension==D3D11_SRV_DIMENSION_BUFFER&&sd.Format==DXGI_FORMAT_UNKNOWN&&sd.Buffer.FirstElement==0&&sd.Buffer.NumElements>=p.w*p.h,"resident GPU layer extent");
  ComPtr<ID3D11Resource> resource;view->GetResource(&resource);ComPtr<ID3D11Buffer> buffer;
  check(resource.As(&buffer),"resident GPU layer buffer");D3D11_BUFFER_DESC bd{};buffer->GetDesc(&bd);
  ComPtr<ID3D11Device> owner;buffer->GetDevice(&owner);
  require(owner.Get()==dev&&bd.StructureByteStride==16&&(bd.MiscFlags&D3D11_RESOURCE_MISC_BUFFER_STRUCTURED),"resident GPU layer device/layout");
  dispatch(1,view);++layers;
 }
 void solid(const float* rgba){require(tile&&layers<256,"resident uniform layer count");for(UINT i=0;i<4;i++){require(std::isfinite(rgba[i]),"resident nonfinite solid");p.solid[i]=rgba[i];}dispatch(2);++layers;}
 void scene_affine(const float* data){require(tile&&cap>=9,"resident affine capacity");for(UINT i=0;i<36;i++)require(std::isfinite(data[i]),"resident affine nonfinite");require(data[33]>0,"resident affine scale");D3D11_BOX box{0,0,0,144,1,1};ctx->UpdateSubresource(src.Get(),0,&box,data,0,0);p.solid[0]=float(w);p.solid[1]=float(h);dispatch(5);}
 void scene_exposure(float gain,float strength){require(tile&&std::isfinite(gain)&&gain>0&&gain<=65536&&std::isfinite(strength)&&strength>=0&&strength<=1,"resident scene exposure");p.solid[0]=gain;p.solid[1]=strength;dispatch(3);}
 void scene_curve(const float* data,UINT rows,UINT axis,UINT extra,float strength,float scale){
  require(tile&&rows>=3&&rows<=511&&rows<=cap&&(rows-1)%2==0&&axis<=4&&extra<=1&&std::isfinite(strength)&&strength>=0&&strength<=1&&std::isfinite(scale)&&scale>0,"resident scene curve");
  for(UINT i=0;i<rows*4;i++)require(std::isfinite(data[i]),"resident curve nonfinite");for(UINT i=1;i<rows;i+=2)require(data[i*4+1]-data[i*4]>=1e-4f,"resident curve knot conditioning");
  D3D11_BOX box{0,0,0,rows*16,1,1};ctx->UpdateSubresource(src.Get(),0,&box,data,0,0);p.pad=float((rows-1)/2);p.solid[0]=float(axis);p.solid[1]=float(extra);p.solid[2]=strength;p.solid[3]=scale;dispatch(4);
 }
 void end_tile(){
  require(tile,"resident tile absent");
  ID3D11RenderTargetView* target=slots[slot].rtv.Get();ctx->OMSetRenderTargets(1,&target,nullptr);ctx->OMSetBlendState(nullptr,nullptr,0xffffffff);
  D3D11_VIEWPORT vp{float(p.x),float(p.y),float(p.w),float(p.h),0,1};ctx->RSSetViewports(1,&vp);ctx->RSSetState(raster.Get());
  ctx->IASetInputLayout(nullptr);ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);ctx->VSSetShader(vs.Get(),nullptr,0);ctx->PSSetShader(ps.Get(),nullptr,0);
  ID3D11Buffer* cb=params.Get();ID3D11ShaderResourceView* sv=accView.Get();ctx->PSSetConstantBuffers(0,1,&cb);ctx->PSSetShaderResources(1,1,&sv);
  ctx->Draw(3,0);ID3D11ShaderResourceView* noSrv=nullptr;ctx->PSSetShaderResources(1,1,&noSrv);ctx->OMSetRenderTargets(0,nullptr,nullptr);
  nextX+=p.w;if(nextX==w){nextX=0;nextY+=rowHeight;}tile=false;
 }
 void finish(){
  require(building&&!tile&&nextX==0&&nextY==h,"resident incomplete frame");
  ctx->End(fence.Get());ctx->Flush();auto deadline=std::chrono::steady_clock::now()+std::chrono::seconds(5);
  for(;;){HRESULT hr=ctx->GetData(fence.Get(),nullptr,0,D3D11_ASYNC_GETDATA_DONOTFLUSH);if(hr==S_OK)break;check(hr,"resident fence");if(std::chrono::steady_clock::now()>=deadline){check(dev->GetDeviceRemovedReason(),"resident fence device status");throw std::runtime_error("resident fence timeout");}Sleep(1);}
  slots[slot].frame=frame;slots[slot].valid=true;building=false;
 }
 void invalidate_all(){require(!building&&!tile,"cannot invalidate active resident frame");for(auto& s:slots)s.valid=false;}
 // Single staging mailbox. Never wait for a scope readback or queue another while busy.
 bool sample_scope(UINT i,uint64_t id,UINT kind,uint64_t& sampled,std::array<UINT,64*36+257>& words,std::array<uint64_t,5>& timing){
  texture(i,id);
  if(!scopeCs){auto compileStart=std::chrono::steady_clock::now();auto code=compile("scope_cs","cs_5_0");check(dev->CreateComputeShader(code->GetBufferPointer(),code->GetBufferSize(),nullptr,&scopeCs),"scope CS");auto reduction=compile("scope_reduce","cs_5_0");check(dev->CreateComputeShader(reduction->GetBufferPointer(),reduction->GetBufferSize(),nullptr,&scopeReduce),"scope reduction CS");
   std::array<float,1024> lut{};for(UINT i=0;i<1024;i++){double p=std::pow(double(i)/1023.,32./2523.);lut[i]=float(10000.*std::pow(std::max(0.,p-3424./4096.)/(2413./128.-2392./128.*p),16384./2610.));}
   D3D11_BUFFER_DESC ld{};ld.ByteWidth=UINT(lut.size()*sizeof(float));ld.Usage=D3D11_USAGE_IMMUTABLE;ld.BindFlags=D3D11_BIND_SHADER_RESOURCE;ld.MiscFlags=D3D11_RESOURCE_MISC_BUFFER_STRUCTURED;ld.StructureByteStride=4;D3D11_SUBRESOURCE_DATA initial{};initial.pSysMem=lut.data();check(dev->CreateBuffer(&ld,&initial,&scopeLut),"scope PQ LUT");D3D11_SHADER_RESOURCE_VIEW_DESC lv{};lv.Format=DXGI_FORMAT_UNKNOWN;lv.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;lv.Buffer.NumElements=1024;check(dev->CreateShaderResourceView(scopeLut.Get(),&lv,&scopeLutView),"scope PQ LUT view");
   D3D11_BUFFER_DESC d{};d.ByteWidth=UINT(words.size()*sizeof(UINT));d.Usage=D3D11_USAGE_DEFAULT;d.BindFlags=D3D11_BIND_UNORDERED_ACCESS;d.MiscFlags=D3D11_RESOURCE_MISC_BUFFER_STRUCTURED;d.StructureByteStride=4;
   check(dev->CreateBuffer(&d,nullptr,&scopeBuffer),"scope compact buffer");D3D11_UNORDERED_ACCESS_VIEW_DESC u{};u.Format=DXGI_FORMAT_UNKNOWN;u.ViewDimension=D3D11_UAV_DIMENSION_BUFFER;u.Buffer.NumElements=UINT(words.size());check(dev->CreateUnorderedAccessView(scopeBuffer.Get(),&u,&scopeUav),"scope UAV");
   d.Usage=D3D11_USAGE_STAGING;d.BindFlags=0;d.CPUAccessFlags=D3D11_CPU_ACCESS_READ;d.MiscFlags=0;d.StructureByteStride=0;check(dev->CreateBuffer(&d,nullptr,&scopeStage),"scope staging");
   D3D11_QUERY_DESC q{};q.Query=D3D11_QUERY_TIMESTAMP_DISJOINT;check(dev->CreateQuery(&q,&scopeDisjoint),"scope disjoint");q.Query=D3D11_QUERY_TIMESTAMP;check(dev->CreateQuery(&q,&scopeStart),"scope timestamp start");check(dev->CreateQuery(&q,&scopeEnd),"scope timestamp end");scopeCompileUs=scope_us(compileStart);
  }
  bool ready=false;
  if(scopePending){
   D3D11_QUERY_DATA_TIMESTAMP_DISJOINT dis{};UINT64 t0=0,t1=0;
   auto query=[&](ID3D11Query* q,void* data,UINT size){auto hr=ctx->GetData(q,data,size,D3D11_ASYNC_GETDATA_DONOTFLUSH);if(hr==S_FALSE)return false;check(hr,"scope timestamp");return true;};
   if(!query(scopeDisjoint.Get(),&dis,sizeof(dis))||!query(scopeStart.Get(),&t0,sizeof(t0))||!query(scopeEnd.Get(),&t1,sizeof(t1)))return false;
   auto mapStart=std::chrono::steady_clock::now();D3D11_MAPPED_SUBRESOURCE m{};HRESULT hr=ctx->Map(scopeStage.Get(),0,D3D11_MAP_READ,D3D11_MAP_FLAG_DO_NOT_WAIT,&m);if(hr==DXGI_ERROR_WAS_STILL_DRAWING)return false;check(hr,"scope nonblocking map");std::memcpy(words.data(),m.pData,words.size()*sizeof(UINT));ctx->Unmap(scopeStage.Get(),0);
   sampled=scopeFrame;scopePending=false;ready=true;
   // UINT64_MAX is unavailable, never zero for a failed GPU clock.
   timing={scopeCompileUs,scopeIssueUs,scope_us(mapStart),(!dis.Disjoint&&dis.Frequency&&t1>=t0)?uint64_t(double(t1-t0)*1e9/double(dis.Frequency)):UINT64_MAX,scopeKind};
  }
  auto issueStart=std::chrono::steady_clock::now();
  if(!slots[i].srv)check(dev->CreateShaderResourceView(slots[i].tex.Get(),nullptr,&slots[i].srv),"scope PQ SRV");
  ID3D11ShaderResourceView* sv=slots[i].srv.Get();ID3D11UnorderedAccessView* uv=scopeUav.Get();ctx->CSSetShader(scopeCs.Get(),nullptr,0);ctx->CSSetShaderResources(2,1,&sv);ctx->CSSetUnorderedAccessViews(1,1,&uv,nullptr);ctx->Begin(scopeDisjoint.Get());ctx->End(scopeStart.Get());const UINT zero[4]={0,0,0,0};ctx->ClearUnorderedAccessViewUint(scopeUav.Get(),zero);ctx->Dispatch(8,5,1);
  ID3D11ShaderResourceView* lut=scopeLutView.Get();ctx->CSSetShaderResources(3,1,&lut);ctx->CSSetShader(scopeReduce.Get(),nullptr,0);D3D11_TEXTURE2D_DESC desc{};slots[i].tex->GetDesc(&desc);ctx->Dispatch((desc.Width+63)/64,(desc.Height+63)/64,1);
  ctx->End(scopeEnd.Get());ctx->End(scopeDisjoint.Get());
  ID3D11ShaderResourceView* noSrv=nullptr;ID3D11UnorderedAccessView* noUav=nullptr;ctx->CSSetShaderResources(2,1,&noSrv);ctx->CSSetShaderResources(3,1,&noSrv);ctx->CSSetUnorderedAccessViews(1,1,&noUav,nullptr);
  ctx->CopyResource(scopeStage.Get(),scopeBuffer.Get());scopeFrame=id;scopeKind=kind;scopeIssueUs=scope_us(issueStart);scopePending=true;return ready;
 }
 ID3D11Texture2D* texture(UINT i,uint64_t id){require(!building&&i<slots.size()&&slots[i].valid&&slots[i].frame==id,"resident frame identity mismatch");return slots[i].tex.Get();}
};
static uint64_t le64(const unsigned char* p){return uint64_t(le32(p))|(uint64_t(le32(p+4))<<32);}
static float read_f32(const unsigned char* p){uint32_t u=le32(p);float f;std::memcpy(&f,&u,4);return f;}
static UINT resident_slots(UINT w,UINT h){return std::min(16u,UINT((64ull*1024*1024)/(uint64_t(w)*h*4)));}
static unsigned cpu_pq(double n){double p=std::pow(std::max(0.,std::min(1.,n/10000.)),2610./16384.);return unsigned(std::round(std::pow((3424./4096.+2413./128.*p)/(1.+2392./128.*p),2523./32.)*1023.));}
static int resident_self_test(bool hardware=false){
 ComPtr<ID3D11Device> dev;ComPtr<ID3D11DeviceContext> ctx;D3D_FEATURE_LEVEL fl;
 check(D3D11CreateDevice(nullptr,hardware?D3D_DRIVER_TYPE_HARDWARE:D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&dev,&fl,&ctx),"resident device test");
 ResidentGpu gpu(dev.Get(),ctx.Get(),5,3,2);
 gpu.begin(0,17);
 for(UINT y=0;y<3;y+=2)for(UINT x=0;x<5;x+=3){
  UINT tw=std::min(3u,5-x),th=std::min(2u,3-y);
  gpu.begin_tile(x,y,tw,th);std::vector<std::array<float,4>> a(tw*th,{.08f,.08f,.08f,1.f}),b(tw*th,{.01f,.01f,.01f,.5f});
  if(x==0&&y==0){
   D3D11_BUFFER_DESC bd{};bd.ByteWidth=UINT(a.size()*16);bd.Usage=D3D11_USAGE_DEFAULT;bd.BindFlags=D3D11_BIND_SHADER_RESOURCE;bd.MiscFlags=D3D11_RESOURCE_MISC_BUFFER_STRUCTURED;bd.StructureByteStride=16;
   D3D11_SUBRESOURCE_DATA data{};data.pSysMem=a.data();ComPtr<ID3D11Buffer> input;
   check(dev->CreateBuffer(&bd,&data,&input),"WARP external GPU buffer");
   D3D11_SHADER_RESOURCE_VIEW_DESC sd{};sd.Format=DXGI_FORMAT_UNKNOWN;sd.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;sd.Buffer.NumElements=UINT(a.size());
   ComPtr<ID3D11ShaderResourceView> view;check(dev->CreateShaderResourceView(input.Get(),&sd,&view),"WARP external GPU SRV");
   gpu.layer_view(view.Get());
  }else gpu.layer(a.data(),UINT(a.size()*16));
  gpu.solid(b.front().data());gpu.end_tile();
 }
 gpu.finish();D3D11_TEXTURE2D_DESC d{};gpu.texture(0,17)->GetDesc(&d);d.Usage=D3D11_USAGE_STAGING;d.BindFlags=0;d.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
 ComPtr<ID3D11Texture2D> read;check(dev->CreateTexture2D(&d,nullptr,&read),"WARP readback");
 ctx->CopyResource(read.Get(),gpu.texture(0,17));D3D11_MAPPED_SUBRESOURCE m{};check(ctx->Map(read.Get(),0,D3D11_MAP_READ,0,&m),"WARP map");
 unsigned want=cpu_pq(400.+600.*100./700.);bool ok=true;unsigned delta=0;
 for(UINT y=0;y<3;y++)for(UINT x=0;x<5;x++){uint32_t v;std::memcpy(&v,static_cast<unsigned char*>(m.pData)+y*m.RowPitch+x*4,4);ok=ok&&(v>>30)==3;for(UINT i=0;i<3;i++){unsigned a=(v>>(i*10))&1023;delta=std::max(delta,a>want?a-want:want-a);}}
 ctx->Unmap(read.Get(),0);require(ok&&delta<=1,"WARP PQ parity");
 gpu.begin(1,19);gpu.begin_tile(0,0,5,3);gpu.end_tile();gpu.finish();require(gpu.texture(0,17)!=gpu.texture(1,19),"resident slot alias");
 ctx->CopyResource(read.Get(),gpu.texture(1,19));check(ctx->Map(read.Get(),0,D3D11_MAP_READ,0,&m),"WARP black map");
 for(UINT y=0;y<3;y++)for(UINT x=0;x<5;x++){uint32_t v;std::memcpy(&v,static_cast<unsigned char*>(m.pData)+y*m.RowPitch+x*4,4);ok=ok&&v==0xc0000000u;}
 ctx->Unmap(read.Get(),0);require(ok,"WARP black tile parity");
 gpu.begin(0,21);gpu.begin_tile(0,0,5,3);const float saturated[]={.20f,.04f,.001f,1};gpu.solid(saturated);gpu.end_tile();gpu.finish();
 ctx->CopyResource(read.Get(),gpu.texture(0,21));check(ctx->Map(read.Get(),0,D3D11_MAP_READ,0,&m),"WARP saturated map");
 const double ns[]={double(saturated[0])*10000.,double(saturated[1])*10000.,double(saturated[2])*10000.};const double lum=.2627*ns[0]+.678*ns[1]+.0593*ns[2],d2=lum-400.,scale=std::min((400.+600.*d2/(600.+d2))/lum,1000./ns[0]);
 for(UINT y=0;y<3;y++)for(UINT x=0;x<5;x++){uint32_t v;std::memcpy(&v,static_cast<unsigned char*>(m.pData)+y*m.RowPitch+x*4,4);for(UINT i=0;i<3;i++){unsigned a=(v>>(i*10))&1023,want2=cpu_pq(ns[i]*scale);delta=std::max(delta,a>want2?a-want2:want2-a);}}
 ctx->Unmap(read.Get(),0);require(delta<=1,"WARP saturated parity");
 bool evicted=false;try{gpu.texture(0,17);}catch(...){evicted=true;}require(evicted,"evicted identity accepted");
 bool stale=false;try{gpu.texture(0,19);}catch(...){stale=true;}require(stale,"stale frame accepted");
 gpu.invalidate_all();bool cleared=false;try{gpu.texture(0,21);}catch(...){cleared=true;}require(cleared,"invalidated slot accepted");
 // CE2 resident post-composite operations: one exposure and one polynomial pass.
 gpu.begin(1,23);gpu.begin_tile(0,0,5,3);const float base[]={.01f,.01f,.01f,1};gpu.solid(base);gpu.scene_exposure(2.f,1.f);
 const float coeff[]={.2627f,.678f,.0593f,0.f, 0.f,1.f,0.f,2.f, 0.f,2.f,0.f,0.f};
 gpu.scene_curve(coeff,3,0,0,1.f,1.f);gpu.end_tile();gpu.finish();
 gpu.begin(0,25);gpu.begin_tile(0,0,5,3);const float ref[]={.04f,.04f,.04f,1};gpu.solid(ref);gpu.end_tile();gpu.finish();
 std::array<UINT,15> first{},second{};ctx->CopyResource(read.Get(),gpu.texture(1,23));check(ctx->Map(read.Get(),0,D3D11_MAP_READ,0,&m),"CE2 WARP first");for(UINT y=0;y<3;y++)for(UINT x=0;x<5;x++)first[y*5+x]=reinterpret_cast<const UINT*>(static_cast<const unsigned char*>(m.pData)+y*m.RowPitch)[x];ctx->Unmap(read.Get(),0);
 ctx->CopyResource(read.Get(),gpu.texture(0,25));check(ctx->Map(read.Get(),0,D3D11_MAP_READ,0,&m),"CE2 WARP reference");for(UINT y=0;y<3;y++)for(UINT x=0;x<5;x++)second[y*5+x]=reinterpret_cast<const UINT*>(static_cast<const unsigned char*>(m.pData)+y*m.RowPitch)[x];ctx->Unmap(read.Get(),0);for(UINT i=0;i<15;i++)for(UINT shift:{0u,10u,20u})require(std::abs(int((first[i]>>shift)&1023)-int((second[i]>>shift)&1023))<=1,"CE2 resident postgrade PQ10 parity");
 std::array<UINT,64*36+257> compact{};uint64_t sampled=0;std::array<uint64_t,5> scopeTiming{};
 require(!gpu.sample_scope(0,25,0,sampled,compact,scopeTiming),"scope first request must not be ready");
 // Test-only flush and bounded wait; runtime sample_scope never flushes or waits.
 ctx->Flush();auto scopeDeadline=std::chrono::steady_clock::now()+std::chrono::seconds(5);
 while(!gpu.sample_scope(0,25,0,sampled,compact,scopeTiming)){require(std::chrono::steady_clock::now()<scopeDeadline,"WARP scope timeout");Sleep(1);}
 require(sampled==25&&scopeTiming[4]==0,"scope identity");for(UINT i=0;i<2304;i++)require(compact[i]==second[0],"scope packed PQ parity");UINT total=0;for(UINT i=2304;i<2560;i++)total+=compact[i];require(total==15,"all-pixel histogram conservation");float maximum=0;std::memcpy(&maximum,&compact[2560],4);double expectedMax=0;for(UINT word:second){double rgb[3];for(UINT c=0;c<3;c++){double p=std::pow(double((word>>(10*c))&1023)/1023.,32./2523.);rgb[c]=10000.*std::pow(std::max(0.,p-3424./4096.)/(2413./128.-2392./128.*p),16384./2610.);}expectedMax=std::max(expectedMax,.2627*rgb[0]+.6780*rgb[1]+.0593*rgb[2]);}require(std::abs(maximum-expectedMax)<=.002*std::max(1.,expectedMax),"all-pixel maximum parity");
 // Nonuniform odd-size fixture across four reduction groups, one sparse highlight.
 ResidentGpu sparse(dev.Get(),ctx.Get(),65,67,1);sparse.begin(0,31);
 const float dark[]={.001f,.001f,.001f,1.f};const float bright[]={.09f,.09f,.09f,1.f};
 sparse.begin_tile(0,0,64,66);sparse.solid(dark);sparse.end_tile();
 sparse.begin_tile(64,0,1,66);sparse.solid(dark);sparse.end_tile();
 sparse.begin_tile(0,66,64,1);sparse.solid(dark);sparse.end_tile();
 sparse.begin_tile(64,66,1,1);sparse.solid(bright);sparse.end_tile();sparse.finish();
 std::array<UINT,64*36+257> sparseWords{};std::array<uint64_t,5> sparseTiming{};uint64_t sparseId=0;
 require(!sparse.sample_scope(0,31,0,sparseId,sparseWords,sparseTiming),"sparse first request");ctx->Flush();auto sparseDeadline=std::chrono::steady_clock::now()+std::chrono::seconds(5);
 while(!sparse.sample_scope(0,31,0,sparseId,sparseWords,sparseTiming)){require(std::chrono::steady_clock::now()<sparseDeadline,"sparse scope timeout");Sleep(1);}
 D3D11_TEXTURE2D_DESC sd{};sparse.texture(0,31)->GetDesc(&sd);sd.Usage=D3D11_USAGE_STAGING;sd.BindFlags=0;sd.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
 ComPtr<ID3D11Texture2D> oracle;check(dev->CreateTexture2D(&sd,nullptr,&oracle),"sparse oracle");ctx->CopyResource(oracle.Get(),sparse.texture(0,31));check(ctx->Map(oracle.Get(),0,D3D11_MAP_READ,0,&m),"sparse readback");
 auto pqY=[](UINT packed){double rgb[3];for(UINT c=0;c<3;c++){double p=std::pow(double((packed>>(10*c))&1023)/1023.,32./2523.);rgb[c]=10000.*std::pow(std::max(0.,p-3424./4096.)/(2413./128.-2392./128.*p),16384./2610.);}return .2627*rgb[0]+.6780*rgb[1]+.0593*rgb[2];};
 std::array<UINT,256> expectedHist{};double sparseMax=0;for(UINT y=0;y<67;y++)for(UINT x=0;x<65;x++){UINT p;std::memcpy(&p,static_cast<unsigned char*>(m.pData)+y*m.RowPitch+x*4,4);double n=pqY(p);sparseMax=std::max(sparseMax,n);++expectedHist[std::min(255u,UINT(std::floor(std::log2(1+n)*256./std::log2(10001.))))];}ctx->Unmap(oracle.Get(),0);
 float sparseGpuMax=0;std::memcpy(&sparseGpuMax,&sparseWords[2560],4);require(sparseId==31&&std::abs(sparseGpuMax-sparseMax)<=.002*std::max(1.,sparseMax),"sparse maximum parity");
 for(UINT i=0;i<256;i++)require(expectedHist[i]==sparseWords[2304+i],"sparse all-pixel histogram parity");
 std::printf("{\"scope\":\"%s\",\"max_pq10_code_delta\":%u,\"resident_slots\":2,\"scope_samples\":2304,\"scope_compile_and_setup_us\":%llu,\"scope_issue_us\":%llu,\"scope_map_us\":%llu,\"scope_dispatch_gpu_ns\":%llu}\n",hardware?"D3D11 hardware offscreen only":"WARP software only",delta,(unsigned long long)scopeTiming[0],(unsigned long long)scopeTiming[1],(unsigned long long)scopeTiming[2],(unsigned long long)scopeTiming[3]);return 0;
}
