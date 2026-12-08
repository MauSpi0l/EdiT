struct Params { count: u32, mode: u32, width: u32, ox: u32, oy: u32, full_w: u32, full_h: u32, pad: u32 };
@group(0) @binding(0) var<storage, read> src: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> dst: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> result: array<vec4<f32>>;
@group(0) @binding(3) var<uniform> p: Params;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
 let i=id.x; if(i>=p.count){return;} let b=dst[i];
 if(p.mode==7u){
  let n=p.width;let lo=src[0].rgb;let hi=src[1].rgb;let x=clamp(b.rgb,vec3<f32>(0.0),vec3<f32>(1.0));
  let code=select(1.099*pow(x,vec3<f32>(0.45))-vec3<f32>(0.099),4.5*x,x<vec3<f32>(0.018));
  let v=clamp((code-lo)/(hi-lo),vec3<f32>(0.0),vec3<f32>(1.0))*f32(n-1u);
  var q=min(vec3<u32>(floor(v)),vec3<u32>(n-2u));let f=v-vec3<f32>(q);
  var axes=array<u32,3>(0u,1u,2u);
  for(var j=0u;j<3u;j++){for(var k=j+1u;k<3u;k++){if(f[axes[j]]<f[axes[k]]){let tmp=axes[j];axes[j]=axes[k];axes[k]=tmp;}}}
  var prev=src[2u+q.x+q.y*n+q.z*n*n].rgb;var c=prev;
  for(var j=0u;j<3u;j++){let ax=axes[j];q[ax]+=1u;let next=src[2u+q.x+q.y*n+q.z*n*n].rgb;c+=f[ax]*(next-prev);prev=next;}
  c=clamp(c,vec3<f32>(0.0),vec3<f32>(1.0));let lin=select(pow((c+vec3<f32>(0.099))/1.099,vec3<f32>(1.0/0.45)),c/4.5,c<vec3<f32>(0.081));result[i]=vec4<f32>(lin,b.a);return;
 }
 if(p.mode==6u){let gain=bitcast<f32>(p.width);let amount=bitcast<f32>(p.ox);let z=b.rgb*gain;let y=dot(z,vec3<f32>(0.2126,0.7152,0.0722));let neutral=clamp(y,0.0,1.0);let d=z-vec3<f32>(y);var scale=1.0;for(var j=0u;j<3u;j++){if(d[j]>0.0){scale=min(scale,(1.0-neutral)/d[j]);}else if(d[j]<0.0){scale=min(scale,-neutral/d[j]);}}let c=clamp(vec3<f32>(neutral)+d*scale,vec3<f32>(0.0),vec3<f32>(1.0));result[i]=vec4<f32>(mix(b.rgb,c,amount),b.a);return;}
 if(p.mode==5u){let dx=2.0*(f32(p.ox+i%p.width)+0.5)/f32(p.full_w)-1.0;let dy=2.0*(f32(p.oy+i/p.width)+0.5)/f32(p.full_h)-1.0;result[i]=vec4<f32>(b.rgb*max(0.0,1.0-0.25*(dx*dx+dy*dy)),b.a);return;}
 let a=src[i];
 if(a.a<=0.0){result[i]=b;return;}
 if(p.mode==0u){result[i]=a+b*(1.0-a.a);return;}
 let s=a.rgb/max(a.a,1e-8);let d=b.rgb/max(b.a,1e-8);var mixv=s;
 switch p.mode {
 case 1u:{mixv=s*d;}
 case 2u:{mixv=vec3<f32>(1.0)-(vec3<f32>(1.0)-s)*(vec3<f32>(1.0)-d);}
 case 3u:{mixv=select(2.0*s*d,vec3<f32>(1.0)-2.0*(vec3<f32>(1.0)-s)*(vec3<f32>(1.0)-d),d>vec3<f32>(0.5));}
 case 4u:{mixv=min(s+d,vec3<f32>(1.0));}
 default:{}
 }
 result[i]=vec4<f32>((1.0-b.a)*a.rgb+(1.0-a.a)*b.rgb+a.a*b.a*mixv,a.a+b.a*(1.0-a.a));
}
