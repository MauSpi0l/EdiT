struct Params { count: u32, mode: u32, width: u32, ox: u32, oy: u32, full_w: u32, full_h: u32, pad: u32 };
@group(0) @binding(0) var<storage, read> src: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> dst: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> result: array<vec4<f32>>;
@group(0) @binding(3) var<uniform> p: Params;
fn open_curve(x:f32)->f32 {
 let n=p.width;let first=src[1u];let last=src[1u+2u*(n-1u)];
 if(x<first.x){if(p.full_h==1u){return first.z;}return first.z+(x-first.x)*src[2u].y/(first.y-first.x);}
 if(x>last.y){if(p.full_h==1u){return last.w;}let c=src[2u+2u*(n-1u)];return last.w+(x-last.y)*(c.y+2.0*c.z+3.0*c.w)/(last.y-last.x);}
 if(x==last.y){return last.w;}
 var low=0u;var high=n;
 loop{if(low>=high){break;}let mid=(low+high)/2u;if(x>=src[1u+2u*mid].y){low=mid+1u;}else{high=mid;}}
 let i=min(low,n-1u);let b=src[1u+2u*i];let c=src[2u+2u*i];let t=(x-b.x)/(b.y-b.x);
 return ((c.w*t+c.z)*t+c.y)*t+c.x;
}
fn ramp(v:f32)->f32{let t=clamp(v,0.,1.);return t*t*(3.-2.*t);}
fn affine_grade(b:vec4<f32>,uv:vec2<f32>)->vec4<f32>{
 let scale=src[8].y;let x=b.rgb/scale;let l=dot(x,src[3].rgb);let inf=src[4];var w=src[3].w;let ev=log2(max(l,1e-30))-log2(0.18);
 if(inf.x==1.){w*=ramp((ev-inf.y+inf.w)/inf.w)*ramp((inf.z+inf.w-ev)/inf.w);}
 if(inf.x==2.){w*=1.-ramp((ev-inf.y+inf.w)/inf.w);}
 if(inf.x==3.){w*=ramp((ev-inf.y)/inf.w);}
 let r=src[5];if(r.z>=0.){let d=min(min(uv.x-r.x,r.x+r.z-uv.x),min(uv.y-r.y,r.y+r.w-uv.y));w*=ramp(d/0.02);}
 let k=src[6];if(k.z>=0.){let d=max(max(k.xy-uv,uv-k.xy-k.zw),vec2<f32>(0.));w*=ramp(length(d)/0.02);}
 let c=src[7];if(c.w>=0.){w*=ramp((length(x-c.rgb)-c.w)/0.02);}
 if(src[8].x>0.){w*=ramp((0.5-l)/0.1);}
 if(w==0.){return b;}
 let q=vec4<f32>(x,1.);let y=vec3<f32>(dot(src[0],q),dot(src[1],q),dot(src[2],q));
 return vec4<f32>((x*(1.-w)+y*w)*scale,b.a);
}
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
 let i=id.x; if(i>=p.count){return;} let b=dst[i];
 if(p.mode==10u){let uv=vec2<f32>((f32(p.ox+i%p.width)+0.5)/f32(p.full_w),(f32(p.oy+i/p.width)+0.5)/f32(p.full_h));result[i]=affine_grade(b,uv);return;}
 if(p.mode==9u){
  let scale=bitcast<f32>(p.full_w);let amount=bitcast<f32>(p.oy);let x=b.rgb/scale;var y=x;
  switch p.ox {
   case 0u:{y=vec3<f32>(open_curve(x.x),open_curve(x.y),open_curve(x.z));}
   case 1u:{y.x=open_curve(x.x);}
   case 2u:{y.y=open_curve(x.y);}
   case 3u:{y.z=open_curve(x.z);}
   default:{let l=dot(x,src[0].rgb);y=x+vec3<f32>(open_curve(l)-l);}
  }
  result[i]=vec4<f32>((x*(1.0-amount)+y*amount)*scale,b.a);return;
 }
 if(p.mode==8u){let gain=bitcast<f32>(p.width);let amount=bitcast<f32>(p.ox);result[i]=vec4<f32>(b.rgb*(1.0-amount)+(b.rgb*gain)*amount,b.a);return;}
 if(p.mode==7u){
  let n=p.width;let lo=src[0].rgb;let hi=src[1].rgb;let x=clamp(b.rgb,vec3<f32>(0.0),vec3<f32>(1.0));
  let code=select(1.099*pow(x,vec3<f32>(0.45))-vec3<f32>(0.099),4.5*x,x<vec3<f32>(0.018));
  let v=clamp((code-lo)/(hi-lo),vec3<f32>(0.0),vec3<f32>(1.0))*f32(n-1u);
  var q=min(vec3<u32>(floor(v)),vec3<u32>(n-2u));let f=v-vec3<f32>(q);
  // Static permutations avoid FXC's dynamic l-value restriction.
  let ex=vec3<u32>(1u,0u,0u);let ey=vec3<u32>(0u,1u,0u);let ez=vec3<u32>(0u,0u,1u);
  var s1=ex;var s2=ey;var s3=ez;var weights=f;
  if(f.x>=f.y){if(f.y>=f.z){}else if(f.x>=f.z){s2=ez;s3=ey;weights=f.xzy;}else{s1=ez;s2=ex;s3=ey;weights=f.zxy;}}
  else{if(f.x>=f.z){s1=ey;s2=ex;weights=f.yxz;}else if(f.y>=f.z){s1=ey;s2=ez;s3=ex;weights=f.yzx;}else{s1=ez;s2=ey;s3=ex;weights=f.zyx;}}
  let q1=q+s1;let q2=q1+s2;let q3=q2+s3;
  let c0=src[2u+q.x+q.y*n+q.z*n*n].rgb;let c1=src[2u+q1.x+q1.y*n+q1.z*n*n].rgb;let c2=src[2u+q2.x+q2.y*n+q2.z*n*n].rgb;let c3=src[2u+q3.x+q3.y*n+q3.z*n*n].rgb;
  var c=c0+weights.x*(c1-c0)+weights.y*(c2-c1)+weights.z*(c3-c2);
  c=clamp(c,vec3<f32>(0.0),vec3<f32>(1.0));let lin=select(pow((c+vec3<f32>(0.099))/1.099,vec3<f32>(1.0/0.45)),c/4.5,c<vec3<f32>(0.081));result[i]=vec4<f32>(lin,b.a);return;
 }
 if(p.mode==6u){let gain=bitcast<f32>(p.width);let amount=bitcast<f32>(p.ox);let z=b.rgb*gain;let y=dot(z,vec3<f32>(0.2126,0.7152,0.0722));let neutral=clamp(y,0.0,1.0);let d=z-vec3<f32>(y);var scale=1.0;if(d.x>0.0){scale=min(scale,(1.0-neutral)/d.x);}else if(d.x<0.0){scale=min(scale,-neutral/d.x);}if(d.y>0.0){scale=min(scale,(1.0-neutral)/d.y);}else if(d.y<0.0){scale=min(scale,-neutral/d.y);}if(d.z>0.0){scale=min(scale,(1.0-neutral)/d.z);}else if(d.z<0.0){scale=min(scale,-neutral/d.z);}let c=clamp(vec3<f32>(neutral)+d*scale,vec3<f32>(0.0),vec3<f32>(1.0));result[i]=vec4<f32>(mix(b.rgb,c,amount),b.a);return;}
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
