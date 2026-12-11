#pragma once
// Same-device GPU plane bridge. Native indexed timeline and diagnostic composition.
// D3D11 decoder arrays cannot be bound as SRVs. Copy one complete slice,
// preserving NV12/P010, into a reusable shader-readable texture.
#include <d3dcompiler.h>
#include <array>
#include <vector>
#include <chrono>
#include <cmath>
#include <cstring>
#include <cstdint>
#include <cstdio>
#include <algorithm>
#include "../native-hdr-presenter/resident.hpp"
static const char* ingest_hlsl=R"HLSL(
Texture2D<uint> Y:register(t0);
Texture2D<uint2> UV:register(t1);
RWStructuredBuffer<float4> linearTile:register(u0);
RWStructuredBuffer<uint> audit:register(u1);
cbuffer P:register(b0){uint ox,oy,w,h;uint shift,bits,full,signal;};
cbuffer E:register(b1){uint sw,sh,cw,ch;float zoom,px,py,angle;float opacity,gain,flip,maskKind;float mx,my,mw,mh;float feather,invert,pad0,pad1;};
float pq(float e){
 float p=pow(saturate(e),32.0/2523.0);
 return pow(max(p-3424.0/4096.0,0)/(2413.0/128.0-2392.0/128.0*p),16384.0/2610.0);
}
float bt(float e){e=saturate(e);return e<0.081?e/4.5:pow((e+0.099)/1.099,1.0/0.45);}
float hlg(float e){e=saturate(e);return e<=0.5?e*e/3.0:(exp((e-0.55991073)/0.17883277)+0.28466892)/12.0;}
float3 decode_color(uint y,float2 uv){
 float k=float(1u<<(bits-8));float maxcode=float((1u<<bits)-1);
 float l=full?float(y)/maxcode:(float(y)-16*k)/(219*k);
 float2 c=(float2(uv)-128*k)/(full?maxcode:224*k);
 float kr=signal==0?0.2126:0.2627,kb=signal==0?0.0722:0.0593;
 float r=l+2*(1-kr)*c.y,b=l+2*(1-kb)*c.x;
 float g=(l-kr*r-kb*b)/(1-kr-kb);
 float3 e=float3(r,g,b),v;
 if(signal==0){
   float3 q=float3(bt(e.r),bt(e.g),bt(e.b));
   v=float3(dot(q,float3(.627404,.329283,.043313)),dot(q,float3(.069097,.91954,.011363)),dot(q,float3(.016391,.088013,.895596)))*.0203;
 }else if(signal==1){v=float3(pq(e.r),pq(e.g),pq(e.b));}
 else{float3 q=float3(hlg(e.r),hlg(e.g),hlg(e.b));v=q*(.1*pow(max(dot(q,float3(.2627,.678,.0593)),0),.2));}
 return v;
}
groupshared uint bad[64],loY[64],hiY[64],lowBits[64],loU[64],hiU[64],loV[64],hiV[64];
void reduce_planes(uint3 id,uint lane,bool writeColor){
 uint i=id.x;bool validLane=i<w*h;
 uint y=0;uint2 uv=uint2(0,0);uint invalid=0;
 if(validLane){
  uint2 p=uint2(ox+i%w,oy+i/w);
  uint y0=Y.Load(int3(p,0));uint2 uv0=UV.Load(int3(p/2,0));
  uint mask=(1u<<shift)-1u;
  invalid=(((y0|uv0.x|uv0.y)&mask)!=0)?1u:0u;
  y=y0>>shift;uv=uv0>>shift;
 }
 bad[lane]=invalid;loY[lane]=validLane?y:0xffffffffu;hiY[lane]=y;lowBits[lane]=y&3u;
 loU[lane]=validLane?uv.x:0xffffffffu;hiU[lane]=uv.x;
 loV[lane]=validLane?uv.y:0xffffffffu;hiV[lane]=uv.y;
 GroupMemoryBarrierWithGroupSync();
 [unroll] for(uint step=32;step>0;step>>=1){
  if(lane<step){
   uint j=lane+step;
   bad[lane]+=bad[j];loY[lane]=min(loY[lane],loY[j]);hiY[lane]=max(hiY[lane],hiY[j]);
   lowBits[lane]|=lowBits[j];loU[lane]=min(loU[lane],loU[j]);hiU[lane]=max(hiU[lane],hiU[j]);
   loV[lane]=min(loV[lane],loV[j]);hiV[lane]=max(hiV[lane],hiV[j]);
  }
  GroupMemoryBarrierWithGroupSync();
 }
 if(lane==0){
  InterlockedAdd(audit[0],bad[0]);InterlockedMin(audit[1],loY[0]);InterlockedMax(audit[2],hiY[0]);
  InterlockedOr(audit[3],lowBits[0]);InterlockedMin(audit[4],loU[0]);InterlockedMax(audit[5],hiU[0]);
  InterlockedMin(audit[6],loV[0]);InterlockedMax(audit[7],hiV[0]);
 }
 if(validLane&&writeColor)linearTile[i]=float4(decode_color(y,uv),1);
}
[numthreads(64,1,1)]
void cs(uint3 id:SV_DispatchThreadID,uint lane:SV_GroupIndex){reduce_planes(id,lane,true);}
[numthreads(64,1,1)]
void audit_only(uint3 id:SV_DispatchThreadID,uint lane:SV_GroupIndex){reduce_planes(id,lane,false);}

// Spatial operations take place in absolute linear light, before mastering.
// Timeline explicitly reconstructs left or centered 4:2:0 chroma at each
// luma coordinate. R12 diagnostic identity retains its nearest sampling.
float2 chroma_at(uint2 p){
 if(pad0==0)return float2(UV.Load(int3(p/2,0))>>shift);
 float2 q=clamp((float2(p)-float2(pad0==2?0:.5,.5))*.5,0,float2(sw/2-1,sh/2-1));
 uint2 a=uint2(floor(q)),b=min(a+1,uint2(sw/2-1,sh/2-1));float2 t=q-float2(a);
 return lerp(lerp(float2(UV.Load(int3(a,0))>>shift),float2(UV.Load(int3(uint2(b.x,a.y),0))>>shift),t.x),lerp(float2(UV.Load(int3(uint2(a.x,b.y),0))>>shift),float2(UV.Load(int3(b,0))>>shift),t.x),t.y);
}
float3 source_at(uint2 p){return decode_color(Y.Load(int3(p,0))>>shift,chroma_at(p));}
[numthreads(64,1,1)]
void editorial(uint3 id:SV_DispatchThreadID){
 uint i=id.x;if(i>=w*h)return;
 float2 d=float2(ox+i%w+.5,oy+i/w+.5)-float2(cw*(.5+px),ch*(.5+py));
 float fit=min(float(cw)/sw,float(ch)/sh)*zoom;
 float sn=sin(angle),co=cos(angle);
 float2 uv=float2((co*d.x+sn*d.y)/(sw*fit)+.5,(-sn*d.x+co*d.y)/(sh*fit)+.5);
 if(flip>0)uv.x=1-uv.x;
 if(any(uv<0)||any(uv>=1)){linearTile[i]=0;return;}
 float2 q=clamp(uv*float2(sw,sh)-.5,0,float2(sw-1,sh-1));
 uint2 a=uint2(floor(q)),b=min(a+1,uint2(sw-1,sh-1));float2 t=q-float2(a);
 float3 rgb;
 if(zoom==1&&px==0&&py==0&&angle==0&&flip==0&&sw==cw&&sh==ch)rgb=source_at(uint2(ox+i%w,oy+i/w));
 else if(t.x==0&&t.y==0)rgb=source_at(a);
 else rgb=lerp(lerp(source_at(a),source_at(uint2(b.x,a.y)),t.x),lerp(source_at(uint2(a.x,b.y)),source_at(b),t.x),t.y);
 float alpha=opacity;
 if(maskKind>0){
  float2 p=(uv-float2(mx,my))*2/float2(mw,mh);
  float dist=maskKind==1?max(abs(p.x),abs(p.y)):length(p);
  float coverage=feather==0?(dist<=1?1:0):saturate((1-dist)/feather);
  if(feather!=0)coverage=coverage*coverage*(3-2*coverage);
  alpha*=invert>0?1-coverage:coverage;
 }
 linearTile[i]=float4(rgb*gain*alpha,alpha);
}
)HLSL";
class PlaneBridge{
 ID3D11Device* dev; ID3D11DeviceContext* ctx; UINT w,h,signal,full,shift,bits;
 ComPtr<ID3D11Texture2D> plane;
 ComPtr<ID3D11ShaderResourceView> y,uv,linearView;
 ComPtr<ID3D11Buffer> linear,params,audit,auditRead,editorParams;
 ComPtr<ID3D11UnorderedAccessView> linearUav,auditUav;
 ComPtr<ID3D11ComputeShader> shader,editorShader;
 struct Params{UINT x,y,w,h,shift,bits,full,signal;};
 void make_buffer(ComPtr<ID3D11Buffer>& b,UINT size,UINT stride,UINT bind){
  D3D11_BUFFER_DESC d{};d.ByteWidth=size;d.Usage=D3D11_USAGE_DEFAULT;d.BindFlags=bind;
  if(stride){d.MiscFlags=D3D11_RESOURCE_MISC_BUFFER_STRUCTURED;d.StructureByteStride=stride;}
  ck(dev->CreateBuffer(&d,nullptr,&b),"ingest buffer");
 }
 void make_uav(ID3D11Buffer* b,UINT count,ComPtr<ID3D11UnorderedAccessView>& out){
  D3D11_UNORDERED_ACCESS_VIEW_DESC d{};d.Format=DXGI_FORMAT_UNKNOWN;d.ViewDimension=D3D11_UAV_DIMENSION_BUFFER;d.Buffer.NumElements=count;
  ck(dev->CreateUnorderedAccessView(b,&d,&out),"ingest UAV");
 }
 void view(DXGI_FORMAT format,ComPtr<ID3D11ShaderResourceView>& out){
  D3D11_SHADER_RESOURCE_VIEW_DESC d{};d.Format=format;d.ViewDimension=D3D11_SRV_DIMENSION_TEXTURE2D;d.Texture2D.MipLevels=1;
  ck(dev->CreateShaderResourceView(plane.Get(),&d,&out),"YUV plane SRV");
 }
public:
 struct Editorial{UINT sw,sh,cw,ch;float zoom,x,y,angle,opacity,gain,flip,maskKind,mx,my,mw,mh,feather,invert,pad0=0,pad1=0;};
 // Independent fixture comparison ONLY; staging and full pixel readback are never
 // enabled by the normal session. Compare visible Y and interleaved UV bytes.
 void compare_reference(std::istream& expected){
  D3D11_TEXTURE2D_DESC d{};plane->GetDesc(&d);
  const UINT bytesPer=bits==10?2u:1u, row=w*bytesPer;
  std::vector<unsigned char> want(size_t(row)*h*3/2);
  require(bool(expected.read(reinterpret_cast<char*>(want.data()),static_cast<std::streamsize>(want.size()))),"truncated reference planes");
  d.Usage=D3D11_USAGE_STAGING;d.BindFlags=0;d.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
  ComPtr<ID3D11Texture2D> staging;ck(dev->CreateTexture2D(&d,nullptr,&staging),"qualification staging");
  ctx->CopyResource(staging.Get(),plane.Get());D3D11_MAPPED_SUBRESOURCE m{};
  ck(ctx->Map(staging.Get(),0,D3D11_MAP_READ,0,&m),"qualification plane map");
  const auto* p=static_cast<const unsigned char*>(m.pData);bool same=m.RowPitch>=row;
  for(UINT y=0;same&&y<h;y++)same=std::memcmp(p+size_t(y)*m.RowPitch,want.data()+size_t(y)*row,row)==0;
  for(UINT y=0;same&&y<h/2;y++)same=std::memcmp(p+size_t(d.Height+y)*m.RowPitch,want.data()+size_t(h+y)*row,row)==0;
  ctx->Unmap(staging.Get(),0);require(same,"independent FFmpeg plane mismatch");
 }
 PlaneBridge(ID3D11Device* d,ID3D11DeviceContext* c,UINT width,UINT height,bool ten,UINT sig,bool isFull):
 dev(d),ctx(c),w(width),h(height),signal(sig),full(isFull?1u:0u),shift(ten?6u:0u),bits(ten?10u:8u){
  require(sig<=2,"unsupported color signal");
  ComPtr<ID3DBlob> code,errors;
  HRESULT hr=D3DCompile(ingest_hlsl,std::strlen(ingest_hlsl),nullptr,nullptr,nullptr,"audit_only","cs_5_0",D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_IEEE_STRICTNESS,0,&code,&errors);
  if(FAILED(hr)&&errors)std::fprintf(stderr,"%.*s\n",int(errors->GetBufferSize()),static_cast<const char*>(errors->GetBufferPointer()));
  ck(hr,"ingest shader compile");ck(dev->CreateComputeShader(code->GetBufferPointer(),code->GetBufferSize(),nullptr,&shader),"ingest shader");
  const UINT cap=std::min(w,512u)*std::min(h,512u);
  make_buffer(linear,cap*16,16,D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_UNORDERED_ACCESS);
  make_buffer(params,sizeof(Params),0,D3D11_BIND_CONSTANT_BUFFER);
  make_buffer(audit,32,4,D3D11_BIND_UNORDERED_ACCESS);
  make_uav(linear.Get(),cap,linearUav);make_uav(audit.Get(),8,auditUav);
  D3D11_SHADER_RESOURCE_VIEW_DESC sd{};sd.Format=DXGI_FORMAT_UNKNOWN;sd.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;sd.Buffer.NumElements=cap;
  ck(dev->CreateShaderResourceView(linear.Get(),&sd,&linearView),"linear tile SRV");
  D3D11_BUFFER_DESC rd{};rd.ByteWidth=32;rd.Usage=D3D11_USAGE_STAGING;rd.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
  ck(dev->CreateBuffer(&rd,nullptr,&auditRead),"audit readback");
 }
 void stage(ID3D11Texture2D* src,UINT sub){
  D3D11_TEXTURE2D_DESC d{};src->GetDesc(&d);
  if(!plane){
   d.ArraySize=1;d.BindFlags=D3D11_BIND_SHADER_RESOURCE;d.MiscFlags=0;
   ck(dev->CreateTexture2D(&d,nullptr,&plane),"shader-readable planar copy");
   view(bits==10?DXGI_FORMAT_R16_UINT:DXGI_FORMAT_R8_UINT,y);
   view(bits==10?DXGI_FORMAT_R16G16_UINT:DXGI_FORMAT_R8G8_UINT,uv);
  }
  D3D11_TEXTURE2D_DESC pd{};plane->GetDesc(&pd);
  require(pd.Width==d.Width&&pd.Height==d.Height&&pd.Format==d.Format,"decoder allocation changed");
  // Retain IMFSample until compose() returns after GPU completion.
  ctx->CopySubresourceRegion(plane.Get(),0,0,0,0,src,sub,nullptr);
  UINT initial[]={0,UINT_MAX,0,0,UINT_MAX,0,UINT_MAX,0};
  ctx->UpdateSubresource(audit.Get(),0,nullptr,initial,0,0);
  for(UINT oy=0;oy<h;oy+=512)for(UINT ox=0;ox<w;ox+=512){
   UINT tw=std::min(512u,w-ox),th=std::min(512u,h-oy);
   Params p{ox,oy,tw,th,shift,bits,full,signal};
   ctx->UpdateSubresource(params.Get(),0,nullptr,&p,0,0);
   ID3D11Buffer* cb=params.Get();ID3D11ShaderResourceView* views[]={y.Get(),uv.Get()};
   ID3D11UnorderedAccessView* outs[]={linearUav.Get(),auditUav.Get()};
   ctx->CSSetShader(shader.Get(),nullptr,0);ctx->CSSetConstantBuffers(0,1,&cb);
   ctx->CSSetShaderResources(0,2,views);ctx->CSSetUnorderedAccessViews(0,2,outs,nullptr);
   ctx->Dispatch((tw*th+63)/64,1,1);
   ID3D11ShaderResourceView* ns[]={nullptr,nullptr};ID3D11UnorderedAccessView* nu[]={nullptr,nullptr};
   ctx->CSSetShaderResources(0,2,ns);ctx->CSSetUnorderedAccessViews(0,2,nu,nullptr);
  }
  ck(dev->GetDeviceRemovedReason(),"ingest device status");
  // Diagnostic only: 32 bytes of reduction counters, never full-frame pixels.
  ctx->CopyResource(auditRead.Get(),audit.Get());
  D3D11_MAPPED_SUBRESOURCE m{};ck(ctx->Map(auditRead.Get(),0,D3D11_MAP_READ,0,&m),"plane audit map");
  std::array<UINT,8> values{};std::memcpy(values.data(),m.pData,32);ctx->Unmap(auditRead.Get(),0);
  require(values[0]==0,"P010 low six bits nonzero");
  require(values[1]<=values[2]&&values[4]<=values[5]&&values[6]<=values[7],"invalid plane audit");
  lastAudit=values;
 }
 std::array<UINT,8> lastAudit{};
 void layer(ResidentGpu& resident,UINT ox,UINT oy,UINT tw,UINT th,const Editorial& e){
  require(plane&&e.sw==w&&e.sh==h&&e.cw==w&&e.ch==h&&tw<=512&&th<=512&&ox+tw<=w&&oy+th<=h,"editorial tile geometry");
  if(!editorShader){
   ComPtr<ID3DBlob> code,errors;HRESULT hr=D3DCompile(ingest_hlsl,std::strlen(ingest_hlsl),nullptr,nullptr,nullptr,"editorial","cs_5_0",D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_IEEE_STRICTNESS,0,&code,&errors);
   if(FAILED(hr)&&errors)std::fprintf(stderr,"%.*s\n",int(errors->GetBufferSize()),static_cast<const char*>(errors->GetBufferPointer()));
   ck(hr,"editorial compile");ck(dev->CreateComputeShader(code->GetBufferPointer(),code->GetBufferSize(),nullptr,&editorShader),"editorial shader");
   make_buffer(editorParams,sizeof(Editorial),0,D3D11_BIND_CONSTANT_BUFFER);
  }
  Params p{ox,oy,tw,th,shift,bits,full,signal};
  ctx->UpdateSubresource(params.Get(),0,nullptr,&p,0,0);ctx->UpdateSubresource(editorParams.Get(),0,nullptr,&e,0,0);
  ID3D11Buffer* cb[]={params.Get(),editorParams.Get()};ID3D11ShaderResourceView* sv[]={y.Get(),uv.Get()};ID3D11UnorderedAccessView* u=linearUav.Get();
  ctx->CSSetShader(editorShader.Get(),nullptr,0);ctx->CSSetConstantBuffers(0,2,cb);ctx->CSSetShaderResources(0,2,sv);ctx->CSSetUnorderedAccessViews(0,1,&u,nullptr);
  ctx->Dispatch((tw*th+63)/64,1,1);ID3D11ShaderResourceView* ns[]={nullptr,nullptr};ID3D11UnorderedAccessView* nu=nullptr;
  ctx->CSSetShaderResources(0,2,ns);ctx->CSSetUnorderedAccessViews(0,1,&nu,nullptr);resident.layer_view(linearView.Get());
 }
 std::array<UINT,8> compose_staged(ResidentGpu& resident,UINT slot,uint64_t id){
  Editorial e{w,h,w,h,1,0,0,0,1,1,0,0,0,0,1,1,0,0};
  resident.begin(slot,id);
  for(UINT oy=0;oy<h;oy+=512)for(UINT ox=0;ox<w;ox+=512){
   UINT tw=std::min(512u,w-ox),th=std::min(512u,h-oy);resident.begin_tile(ox,oy,tw,th);layer(resident,ox,oy,tw,th,e);resident.end_tile();
  }
  resident.finish();(void)resident.texture(slot,id);return lastAudit;
 }
 std::array<UINT,8> compose(ResidentGpu& resident,UINT slot,ID3D11Texture2D* src,UINT sub,uint64_t id){stage(src,sub);return compose_staged(resident,slot,id);}
};
