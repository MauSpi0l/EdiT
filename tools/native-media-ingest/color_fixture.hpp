// Hosted WARP test: independent integer textures emulate the two plane views.
// No claim about actual DXVA allocations, physical GPU or chroma interpolation.
static int color_fixture(const wchar_t* path){
 std::ifstream f{std::filesystem::path(path)};std::string magic;
 require(bool(f>>magic)&&magic=="R12COLOR2","invalid color fixture");
 ComPtr<ID3D11Device> dev;ComPtr<ID3D11DeviceContext> ctx;D3D_FEATURE_LEVEL fl{};
 ck(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_WARP,nullptr,0,nullptr,0,D3D11_SDK_VERSION,&dev,&fl,&ctx),"WARP fixture device");
 ComPtr<ID3DBlob> code,errors;
 HRESULT hr=D3DCompile(ingest_hlsl,std::strlen(ingest_hlsl),nullptr,nullptr,nullptr,"cs","cs_5_0",D3DCOMPILE_ENABLE_STRICTNESS|D3DCOMPILE_IEEE_STRICTNESS,0,&code,&errors);
 if(FAILED(hr)&&errors)std::fprintf(stderr,"%.*s\n",int(errors->GetBufferSize()),static_cast<const char*>(errors->GetBufferPointer()));
 ck(hr,"fixture compile");ComPtr<ID3D11ComputeShader> shader;
 ck(dev->CreateComputeShader(code->GetBufferPointer(),code->GetBufferSize(),nullptr,&shader),"fixture shader");
 constexpr UINT w=70,h=2,n=w*h; // 140 pixels: partial group must not deadlock or pollute extrema
 auto buffer=[&](UINT bytes,UINT stride,UINT bind, bool staging){
  D3D11_BUFFER_DESC d{};d.ByteWidth=bytes;d.BindFlags=bind;d.Usage=staging?D3D11_USAGE_STAGING:D3D11_USAGE_DEFAULT;
  if(staging)d.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
  else if(stride){d.MiscFlags=D3D11_RESOURCE_MISC_BUFFER_STRUCTURED;d.StructureByteStride=stride;}
  ComPtr<ID3D11Buffer> b;ck(dev->CreateBuffer(&d,nullptr,&b),"fixture buffer");return b;
 };
 auto uav=[&](ID3D11Buffer* b,UINT count){
  D3D11_UNORDERED_ACCESS_VIEW_DESC d{};d.Format=DXGI_FORMAT_UNKNOWN;d.ViewDimension=D3D11_UAV_DIMENSION_BUFFER;d.Buffer.NumElements=count;
  ComPtr<ID3D11UnorderedAccessView> v;ck(dev->CreateUnorderedAccessView(b,&d,&v),"fixture UAV");return v;
 };
 auto linear=buffer(n*16,16,D3D11_BIND_UNORDERED_ACCESS|D3D11_BIND_SHADER_RESOURCE,false),audit=buffer(32,4,D3D11_BIND_UNORDERED_ACCESS,false);
 auto lr=buffer(n*16,0,0,true),ar=buffer(32,0,0,true),cb=buffer(32,0,D3D11_BIND_CONSTANT_BUFFER,false);
 auto lu=uav(linear.Get(),n),au=uav(audit.Get(),8);
 D3D11_SHADER_RESOURCE_VIEW_DESC sd{};sd.Format=DXGI_FORMAT_UNKNOWN;sd.ViewDimension=D3D11_SRV_DIMENSION_BUFFER;sd.Buffer.NumElements=n;
 ComPtr<ID3D11ShaderResourceView> layer;ck(dev->CreateShaderResourceView(linear.Get(),&sd,&layer),"fixture linear SRV");
 ResidentGpu resident(dev.Get(),ctx.Get(),w,h,1);
 D3D11_TEXTURE2D_DESC td{};td.Width=w;td.Height=h;td.MipLevels=1;td.ArraySize=1;td.Format=DXGI_FORMAT_R10G10B10A2_UNORM;td.SampleDesc.Count=1;td.Usage=D3D11_USAGE_STAGING;td.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
 ComPtr<ID3D11Texture2D> pqRead;ck(dev->CreateTexture2D(&td,nullptr,&pqRead),"fixture PQ readback");
 auto texture=[&](UINT tw,UINT th,DXGI_FORMAT fmt,const void* data,UINT pitch){
  D3D11_TEXTURE2D_DESC d{};d.Width=tw;d.Height=th;d.ArraySize=1;d.MipLevels=1;d.Format=fmt;d.SampleDesc.Count=1;d.Usage=D3D11_USAGE_IMMUTABLE;d.BindFlags=D3D11_BIND_SHADER_RESOURCE;
  D3D11_SUBRESOURCE_DATA init{};init.pSysMem=data;init.SysMemPitch=pitch;
  ComPtr<ID3D11Texture2D> t;ck(dev->CreateTexture2D(&d,&init,&t),"fixture texture");
  ComPtr<ID3D11ShaderResourceView> v;ck(dev->CreateShaderResourceView(t.Get(),nullptr,&v),"fixture SRV");return v;
 };
 UINT cases=0;double maxError=0;UINT badCases=0,maxPqDelta=0;
 UINT bits,mode,full,a,z,u,v;float expect[6]{};uint32_t expectedPq[2]{};
 while(f>>bits){
  require(bool(f>>mode>>full>>a>>z>>u>>v>>expect[0]>>expect[1]>>expect[2]>>expect[3]>>expect[4]>>expect[5]>>expectedPq[0]>>expectedPq[1]),"truncated fixture");
  require((bits==8||bits==10)&&mode<=2&&full<=1&&cases<32,"invalid fixture case");
  UINT shift=bits==10?6u:0u;
  for(UINT corrupt=0;corrupt<=(bits==10?1u:0u);++corrupt){
   // R16 integer textures also exercise the NV12 integer-code path;
   // the bit shift is zero for eight-bit code values.
   std::vector<uint16_t> ys(n,uint16_t(a<<shift)),uvs(w);
   ys.back()=uint16_t((z<<shift)|corrupt);
   for(UINT i=0;i<w;i+=2){uvs[i]=uint16_t(u<<shift);uvs[i+1]=uint16_t(v<<shift);}
   auto yv=texture(w,h,DXGI_FORMAT_R16_UINT,ys.data(),w*2);
   auto cv=texture(w/2,h/2,DXGI_FORMAT_R16G16_UINT,uvs.data(),w*2);
   UINT p[]={0,0,w,h,shift,bits,full,mode};UINT init[]={0,UINT_MAX,0,0,UINT_MAX,0,UINT_MAX,0};
   ctx->UpdateSubresource(cb.Get(),0,nullptr,p,0,0);ctx->UpdateSubresource(audit.Get(),0,nullptr,init,0,0);
   ID3D11Buffer* c=cb.Get();ID3D11ShaderResourceView* sv[]={yv.Get(),cv.Get()};ID3D11UnorderedAccessView* uv[]={lu.Get(),au.Get()};
   ctx->CSSetShader(shader.Get(),nullptr,0);ctx->CSSetConstantBuffers(0,1,&c);ctx->CSSetShaderResources(0,2,sv);ctx->CSSetUnorderedAccessViews(0,2,uv,nullptr);
   ctx->Dispatch((n+63)/64,1,1);ID3D11ShaderResourceView* ns[]={nullptr,nullptr};ID3D11UnorderedAccessView* nu[]={nullptr,nullptr};
   ctx->CSSetShaderResources(0,2,ns);ctx->CSSetUnorderedAccessViews(0,2,nu,nullptr);
   ctx->CopyResource(lr.Get(),linear.Get());ctx->CopyResource(ar.Get(),audit.Get());
   D3D11_MAPPED_SUBRESOURCE m{};ck(ctx->Map(ar.Get(),0,D3D11_MAP_READ,0,&m),"fixture audit map");
   UINT actual[8];std::memcpy(actual,m.pData,32);ctx->Unmap(ar.Get(),0);
   UINT want[]={corrupt,std::min(a,z),std::max(a,z),(a|z)&3,u,u,v,v};
   require(std::memcmp(actual,want,32)==0,"group reduction mismatch");
   ck(ctx->Map(lr.Get(),0,D3D11_MAP_READ,0,&m),"fixture linear map");
   const float* px=static_cast<const float*>(m.pData);bool ok=true;
   for(UINT i=0;i<n;++i){for(UINT j=0;j<3;++j){
    double e=std::abs(double(px[i*4+j])-expect[(i==n-1?3:0)+j]);ok=ok&&std::isfinite(e)&&e<=0.00015;maxError=std::max(maxError,e);
   }ok=ok&&px[i*4+3]==1.f;}
   ctx->Unmap(lr.Get(),0);require(ok,"Color Authority shader parity exceeded");badCases+=corrupt;
   // Actual same-device GPU FP32 layer feeds the production resident compositor.
   resident.begin(0,cases*2+corrupt);resident.begin_tile(0,0,w,h);resident.layer_view(layer.Get());resident.end_tile();resident.finish();
   ctx->CopyResource(pqRead.Get(),resident.texture(0,cases*2+corrupt));
   ck(ctx->Map(pqRead.Get(),0,D3D11_MAP_READ,0,&m),"fixture PQ map");
   for(UINT y=0;y<h;++y)for(UINT x=0;x<w;++x){
    uint32_t actual=0;std::memcpy(&actual,static_cast<const unsigned char*>(m.pData)+size_t(y)*m.RowPitch+x*4,4);
    uint32_t want=expectedPq[y*w+x==n-1?1:0];ok=ok&&(actual>>30)==3;
    for(UINT c=0;c<3;c++){UINT a=(actual>>(10*c))&1023,b=(want>>(10*c))&1023;maxPqDelta=std::max(maxPqDelta,a>b?a-b:b-a);}
   }
   ctx->Unmap(pqRead.Get(),0);require(ok&&maxPqDelta<=1,"end-to-end PQ10 parity exceeded");
  }
  ++cases;
 }
 require(f.eof()&&cases==32&&badCases==24,"incomplete oracle fixture");
 std::cout<<"{\"cases\":"<<cases<<",\"corrupt_cases\":"<<badCases<<",\"max_linear_error\":"<<maxError<<",\"max_pq10_code_delta\":"<<maxPqDelta<<",\"scope\":\"WARP synthetic plane shader\",\"physical\":\"NOT_MEASURED\"}\n";
 return 0;
}
