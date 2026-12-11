// Independent synthetic native/native/CPU composition with actual editorial HLSL.
static int editorial_fixture(const wchar_t* path){
 std::ifstream f{std::filesystem::path(path)};std::string magic;
 require(bool(f>>magic)&&magic=="R13EDITOR2","invalid editorial fixture");
 constexpr UINT w=8,h=6,n=w*h;
 ComPtr<ID3D11Device> dev;ComPtr<ID3D11DeviceContext> ctx;D3D_FEATURE_LEVEL fl{};
 ck(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&dev,&fl,&ctx),"editorial WARP");
 ComPtr<ID3DBlob> code,errors;
 HRESULT hr=D3DCompile(ingest_hlsl,std::strlen(ingest_hlsl),nullptr,nullptr,nullptr,"editorial","cs_5_0",D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_IEEE_STRICTNESS,0,&code,&errors);
 if(FAILED(hr)&&errors)std::fprintf(stderr,"%.*s\n",int(errors->GetBufferSize()),static_cast<const char*>(errors->GetBufferPointer()));
 ck(hr,"editorial fixture compile");ComPtr<ID3D11ComputeShader> shader;
 ck(dev->CreateComputeShader(code->GetBufferPointer(),code->GetBufferSize(),nullptr,&shader),"editorial fixture shader");
 auto buffer=[&](UINT bytes,UINT stride,UINT bind){
  D3D11_BUFFER_DESC d{};d.ByteWidth=bytes;d.Usage=D3D11_USAGE_DEFAULT;d.BindFlags=bind;
  if(stride){d.MiscFlags=D3D11_RESOURCE_MISC_BUFFER_STRUCTURED;d.StructureByteStride=stride;}
  ComPtr<ID3D11Buffer> b;ck(dev->CreateBuffer(&d,nullptr,&b),"editorial fixture buffer");return b;
 };
 auto linear=buffer(n*16,16,D3D11_BIND_UNORDERED_ACCESS|D3D11_BIND_SHADER_RESOURCE);
 auto cb=buffer(32,0,D3D11_BIND_CONSTANT_BUFFER),eb=buffer(sizeof(PlaneBridge::Editorial),0,D3D11_BIND_CONSTANT_BUFFER);
 D3D11_SHADER_RESOURCE_VIEW_DESC sd{};sd.Format=DXGI_FORMAT_UNKNOWN;sd.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;sd.Buffer.NumElements=n;
 ComPtr<ID3D11ShaderResourceView> layer;ck(dev->CreateShaderResourceView(linear.Get(),&sd,&layer),"editorial fixture SRV");
 D3D11_UNORDERED_ACCESS_VIEW_DESC ud{};ud.Format=DXGI_FORMAT_UNKNOWN;ud.ViewDimension=D3D11_UAV_DIMENSION_BUFFER;ud.Buffer.NumElements=n;
 ComPtr<ID3D11UnorderedAccessView> uav;ck(dev->CreateUnorderedAccessView(linear.Get(),&ud,&uav),"editorial fixture UAV");
 auto texture=[&](UINT tw,UINT th,DXGI_FORMAT fmt,const void* data,UINT pitch){
  D3D11_TEXTURE2D_DESC d{};d.Width=tw;d.Height=th;d.ArraySize=1;d.MipLevels=1;d.Format=fmt;d.SampleDesc.Count=1;d.Usage=D3D11_USAGE_IMMUTABLE;d.BindFlags=D3D11_BIND_SHADER_RESOURCE;
  D3D11_SUBRESOURCE_DATA init{};init.pSysMem=data;init.SysMemPitch=pitch;
  ComPtr<ID3D11Texture2D> t;ck(dev->CreateTexture2D(&d,&init,&t),"editorial fixture texture");
  ComPtr<ID3D11ShaderResourceView> v;ck(dev->CreateShaderResourceView(t.Get(),nullptr,&v),"editorial fixture texture SRV");return v;
 };

 ResidentGpu resident(dev.Get(),ctx.Get(),w,h,1);
 D3D11_TEXTURE2D_DESC td{};td.Width=w;td.Height=h;td.MipLevels=1;td.ArraySize=1;td.Format=DXGI_FORMAT_R10G10B10A2_UNORM;td.SampleDesc.Count=1;td.Usage=D3D11_USAGE_STAGING;td.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
 ComPtr<ID3D11Texture2D> read;ck(dev->CreateTexture2D(&td,nullptr,&read),"editorial fixture readback");
 UINT maxDelta=0;
 for(UINT c=0;c<3;++c){
  std::array<PlaneBridge::Editorial,2> edit{};
  std::array<ComPtr<ID3D11ShaderResourceView>,2> ys,chroma;
  for(UINT k=0;k<2;++k){
   UINT siting=0;require(bool(f>>siting)&&(siting==1||siting==2),"editorial chroma siting");
   float p[14];for(auto& x:p)require(bool(f>>x)&&std::isfinite(x),"editorial fixture parameters");
   edit[k]={w,h,w,h,p[0],p[1],p[2],p[3],p[4],p[5],p[6],p[7],p[8],p[9],p[10],p[11],p[12],p[13]};
   edit[k].pad0=float(siting);
   uint16_t y[n];for(auto& x:y){UINT v;require(bool(f>>v)&&v<=1023,"editorial fixture code");x=uint16_t(v<<6);}
   ys[k]=texture(w,h,DXGI_FORMAT_R16_UINT,y,w*2);
   uint16_t uv[n/2];for(auto& x:uv){UINT v;require(bool(f>>v)&&v<=1023,"editorial fixture UV");x=uint16_t(v<<6);}
   chroma[k]=texture(w/2,h/2,DXGI_FORMAT_R16G16_UINT,uv,w*2);
  }
  float solid[4];for(auto& x:solid)require(bool(f>>x),"editorial fixture conventional layer");
  uint32_t expected[n];for(auto& x:expected)require(bool(f>>x),"editorial fixture expected words");
  resident.begin(0,c+1);
  for(UINT oy=0;oy<h;oy+=3)for(UINT ox=0;ox<w;ox+=5){
   UINT tw=std::min(5u,w-ox),th=std::min(3u,h-oy);resident.begin_tile(ox,oy,tw,th);
   for(UINT k=0;k<2;++k){
    UINT p[]={ox,oy,tw,th,6,10,1,1};
    ctx->UpdateSubresource(cb.Get(),0,nullptr,p,0,0);ctx->UpdateSubresource(eb.Get(),0,nullptr,&edit[k],0,0);
    ID3D11Buffer* cbs[]={cb.Get(),eb.Get()};ID3D11ShaderResourceView* views[]={ys[k].Get(),chroma[k].Get()};ID3D11UnorderedAccessView* u=uav.Get();
    ctx->CSSetShader(shader.Get(),nullptr,0);ctx->CSSetConstantBuffers(0,2,cbs);ctx->CSSetShaderResources(0,2,views);ctx->CSSetUnorderedAccessViews(0,1,&u,nullptr);
    ctx->Dispatch((tw*th+63)/64,1,1);
    ID3D11ShaderResourceView* ns[]={nullptr,nullptr};ID3D11UnorderedAccessView* nu=nullptr;
    ctx->CSSetShaderResources(0,2,ns);ctx->CSSetUnorderedAccessViews(0,1,&nu,nullptr);
    resident.layer_view(layer.Get());if(k==0)resident.solid(solid);
   }
   resident.end_tile();
  }
  resident.finish();ctx->CopyResource(read.Get(),resident.texture(0,c+1));D3D11_MAPPED_SUBRESOURCE m{};
  ck(ctx->Map(read.Get(),0,D3D11_MAP_READ,0,&m),"editorial fixture map");bool ok=true;
  for(UINT y=0;y<h;++y)for(UINT x=0;x<w;++x){
   uint32_t actual=0;std::memcpy(&actual,static_cast<const unsigned char*>(m.pData)+size_t(y)*m.RowPitch+x*4,4);
   uint32_t want=expected[y*w+x];ok=ok&&(actual>>30)==3;
   for(UINT j=0;j<3;++j){UINT a=(actual>>(10*j))&1023,b=(want>>(10*j))&1023;maxDelta=std::max(maxDelta,a>b?a-b:b-a);}
  }
  ctx->Unmap(read.Get(),0);require(ok&&maxDelta<=1,"native editorial PQ10 parity exceeded");
 }
 std::string extra;require(!(f>>extra),"extra editorial fixture data");
 std::printf("{\"editorial_cases\":3,\"pixels\":144,\"max_pq10_code_delta\":%u,\"scope\":\"WARP synthetic mixed layers; not physical decoder\",\"physical\":\"NOT_MEASURED\"}\n",maxDelta);return 0;
}
