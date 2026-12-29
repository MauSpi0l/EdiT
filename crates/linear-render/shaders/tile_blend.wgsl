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
 if(p.mode>=300u){
  // Mezcla en gamma sRGB declarada: codifica, mezcla, decodifica.
  let a=src[i];
  let ea=vec4<f32>(enc_srgb(a.rgb/max(a.a,1e-8))*a.a,a.a);
  let eb=vec4<f32>(enc_srgb(b.rgb/max(b.a,1e-8))*b.a,b.a);
  let q=over_premult(ea,eb,p.mode-300u);
  result[i]=vec4<f32>(dec_srgb(q.rgb/max(q.a,1e-8))*q.a,q.a);return;
 }
 if(p.mode>=200u){result[i]=over_premult(src[i],b,p.mode-200u);return;}
 if(p.mode==11u){
  let uv=vec2<f32>(f32(p.ox+i%p.width)/f32(p.full_w),f32(p.oy+i/p.width)/f32(p.full_h));
  result[i]=programa_apply(b,uv);return;
 }
 if(p.mode==12u||p.mode==13u){
  // Desenfoque separable triangular residente (H/V), bordes clamp.
  let radio=i32(p.ox);let ancho=i32(p.width);let alto=i32(p.full_h);
  let x=i32(i%p.width);let y=i32(i/p.width);
  var acc=vec4<f32>(0.0);var suma=0.0;
  for(var d=-radio;d<=radio;d++){
   var sx=x;var sy=y;
   if(p.mode==12u){sx=clamp(x+d,0,ancho-1);}else{sy=clamp(y+d,0,alto-1);}
   let w=f32(radio+1-abs(d));
   acc+=dst[u32(sy)*p.width+u32(sx)]*w;suma+=w;
  }
  result[i]=acc/suma;return;
 }
 if(p.mode==14u){
  // Escalado bilineal en lineal: dst=entrada (width x full_h), salida ox x oy.
  let sw=f32(p.width);let sh=f32(p.full_h);
  let dx=i%p.ox;let dy=i/p.ox;
  let fx=(f32(dx)+0.5)*sw/f32(p.ox)-0.5;
  let fy=(f32(dy)+0.5)*sh/f32(p.oy)-0.5;
  let x0=clamp(floor(fx),0.0,sw-1.0);let y0=clamp(floor(fy),0.0,sh-1.0);
  let x1=min(x0+1.0,sw-1.0);let y1=min(y0+1.0,sh-1.0);
  let tx=clamp(fx-x0,0.0,1.0);let ty=clamp(fy-y0,0.0,1.0);
  let a00=dst[u32(y0)*p.width+u32(x0)];let a10=dst[u32(y0)*p.width+u32(x1)];
  let a01=dst[u32(y1)*p.width+u32(x0)];let a11=dst[u32(y1)*p.width+u32(x1)];
  result[i]=mix(mix(a00,a10,tx),mix(a01,a11,tx),ty);return;
 }
 if(p.mode==15u){result[i]=src[i]+b*bitcast<f32>(p.width);return;}
 if(p.mode==16u){result[i]=b;return;}
 if(p.mode==17u){result[i]=vec4<f32>(0.0);return;}
 if(p.mode==19u){
  let uv=vec2<f32>(f32(p.ox+i%p.width)/f32(p.full_w),f32(p.oy+i/p.width)/f32(p.full_h));
  let m=mascara_programa(p.pad,b,uv);
  result[i]=vec4<f32>(m,m,m,1.0);return;
 }
 if(p.mode==20u){
  let factor=bitcast<f32>(p.ox)*src[i].x;
  result[i]=vec4<f32>(b.rgb*factor,b.a*factor);return;
 }
 result[i]=b;
}
// --- Programa residente fusionado y superficies (modos 11..20, 200+, 300+) ---
fn lum3(c:vec3<f32>)->f32{return 0.3*c.x+0.59*c.y+0.11*c.z;}
fn span3(c:vec3<f32>)->vec2<f32>{return vec2<f32>(min(c.x,min(c.y,c.z)),max(c.x,max(c.y,c.z)));}
fn sat3(c:vec3<f32>,s:vec3<f32>)->vec3<f32>{let a=span3(c);let b=span3(s);if(a.x==a.y){return vec3<f32>(0.0);}return (c-vec3<f32>(a.x))*(b.y-b.x)/(a.y-a.x);}
fn set_lum3(c0:vec3<f32>,l:f32)->vec3<f32>{let c=c0+vec3<f32>(l-lum3(c0));let a=span3(c);var scale=1.0;if(a.x<0.0&&a.x<l){scale=min(scale,l/(l-a.x));}if(a.y>1.0&&a.y>l){scale=min(scale,(1.0-l)/(a.y-l));}return vec3<f32>(l)+(c-vec3<f32>(l))*scale;}
fn blend_value(mode:u32,s:vec3<f32>,d:vec3<f32>)->vec3<f32>{
 switch mode {
  case 1u:{return s*d;}
  case 2u:{return vec3<f32>(1.0)-(vec3<f32>(1.0)-s)*(vec3<f32>(1.0)-d);}
  case 3u:{return select(2.0*s*d,vec3<f32>(1.0)-2.0*(vec3<f32>(1.0)-s)*(vec3<f32>(1.0)-d),d>vec3<f32>(0.5));}
  case 4u:{return min(s+d,vec3<f32>(1.0));}
  case 5u:{return abs(s-d);}
  case 6u:{return min(s,d);}
  case 7u:{return max(s,d);}
  case 8u:{return set_lum3(sat3(s,d),lum3(d));}
  case 9u:{return set_lum3(sat3(d,s),lum3(d));}
  case 10u:{return set_lum3(s,lum3(d));}
  case 11u:{return set_lum3(d,lum3(s));}
  default:{return s;}
 }
}
fn over_premult(a:vec4<f32>,b:vec4<f32>,mode:u32)->vec4<f32>{
 if(a.a<=0.0){return b;}
 if(mode==0u){return a+b*(1.0-a.a);}
 let s=a.rgb/max(a.a,1e-8);let d=b.rgb/max(b.a,1e-8);
 let mixv=blend_value(mode,s,d);
 return vec4<f32>((1.0-b.a)*a.rgb+(1.0-a.a)*b.rgb+a.a*b.a*mixv,a.a+b.a*(1.0-a.a));
}
fn enc_srgb(v:vec3<f32>)->vec3<f32>{return select(1.055*pow(max(v,vec3<f32>(0.0)),vec3<f32>(1.0/2.4))-vec3<f32>(0.055),12.92*v,v<=vec3<f32>(0.0031308));}
fn dec_srgb(v:vec3<f32>)->vec3<f32>{return select(pow((v+vec3<f32>(0.055))/1.055,vec3<f32>(2.4)),v/12.92,v<=vec3<f32>(0.04045));}
fn rgb_hsl(rgb:vec3<f32>)->vec3<f32>{
 let mx=max(rgb.x,max(rgb.y,rgb.z));let mn=min(rgb.x,min(rgb.y,rgb.z));
 let l=(mx+mn)/2.0;let d=mx-mn;
 if(d<1e-9){return vec3<f32>(0.0,0.0,l);}
 var s=0.0;if(l>0.5){s=d/(2.0-mx-mn);}else{s=d/(mx+mn);}
 var h=0.0;
 if(mx==rgb.x){h=((rgb.y-rgb.z)/d)%6.0;if(h<0.0){h+=6.0;}}
 else if(mx==rgb.y){h=(rgb.z-rgb.x)/d+2.0;}
 else{h=(rgb.x-rgb.y)/d+4.0;}
 h=h/6.0;if(h<0.0){h+=1.0;}if(h>=1.0){h-=1.0;}
 return vec3<f32>(h,clamp(s,0.0,1.0),l);
}
fn hsl_rgb(hsl:vec3<f32>)->vec3<f32>{
 var h=hsl.x%1.0;if(h<0.0){h+=1.0;}
 let s=hsl.y;let l=hsl.z;
 if(s<1e-9){return vec3<f32>(l);}
 let c=(1.0-abs(2.0*l-1.0))*s;
 let x=c*(1.0-abs((h*6.0)%2.0-1.0));
 let m=l-c/2.0;
 var base=vec3<f32>(c,0.0,x);
 let sector=u32(h*6.0);
 switch sector {
  case 0u:{base=vec3<f32>(c,x,0.0);}
  case 1u:{base=vec3<f32>(x,c,0.0);}
  case 2u:{base=vec3<f32>(0.0,c,x);}
  case 3u:{base=vec3<f32>(0.0,x,c);}
  case 4u:{base=vec3<f32>(x,0.0,c);}
  default:{base=vec3<f32>(c,0.0,x);}
 }
 return base+vec3<f32>(m);
}
fn curva_eval(base:u32,n:u32,x:f32)->f32{
 // Puntos empaquetados dos por vec4 desde src[base].
 let p0=src[base].xy;
 let plast=select(src[base+(n-1u)/2u].xy,src[base+(n-1u)/2u].zw,(n-1u)%2u==1u);
 if(x<=p0.x){let p1=src[base].zw;return p0.y+(x-p0.x)*(p1.y-p0.y)/(p1.x-p0.x);}
 if(x>=plast.x){
  let prev=select(src[base+(n-2u)/2u].xy,src[base+(n-2u)/2u].zw,(n-2u)%2u==1u);
  return plast.y+(x-plast.x)*(plast.y-prev.y)/(plast.x-prev.x);
 }
 var i=0u;
 loop{if(i+1u>=n){break;}
  let q=select(src[base+(i+1u)/2u].xy,src[base+(i+1u)/2u].zw,(i+1u)%2u==1u);
  if(q.x>x){break;}i+=1u;}
 let a=select(src[base+i/2u].xy,src[base+i/2u].zw,i%2u==1u);
 let b=select(src[base+(i+1u)/2u].xy,src[base+(i+1u)/2u].zw,(i+1u)%2u==1u);
 let t=(x-a.x)/(b.x-a.x);
 var m0=(b.y-a.y)/(b.x-a.x);
 if(i>0u){let prev=select(src[base+(i-1u)/2u].xy,src[base+(i-1u)/2u].zw,(i-1u)%2u==1u);m0=(b.y-prev.y)/(b.x-prev.x);}
 var m1=(b.y-a.y)/(b.x-a.x);
 if(i+2u<n){let nxt=select(src[base+(i+2u)/2u].xy,src[base+(i+2u)/2u].zw,(i+2u)%2u==1u);m1=(nxt.y-a.y)/(nxt.x-a.x);}
 let t2=t*t;let t3=t2*t;
 let h=(2.0*t3-3.0*t2+1.0)*a.y+(t3-2.0*t2+t)*(b.x-a.x)*m0+(-2.0*t3+3.0*t2)*b.y+(t3-t2)*(b.x-a.x)*m1;
 return clamp(h,min(a.y,b.y)-0.25,max(a.y,b.y)+0.25);
}
fn primarias_apply(pc:u32,p:vec4<f32>)->vec4<f32>{
 let lift=src[pc].rgb;let gamma=src[pc+1u].rgb;let gain=src[pc+2u].rgb;let offset=src[pc+3u].rgb;
 let levantado=p.rgb+lift*(vec3<f32>(1.0)-clamp(p.rgb,vec3<f32>(0.0),vec3<f32>(1.0)));
 let signo=sign(levantado);
 let g=signo*pow(abs(levantado),vec3<f32>(1.0)/gamma);
 return vec4<f32>(g*gain+offset,p.a);
}
fn banda(v:f32,mn:f32,mx:f32,suavidad:f32)->f32{
 let s=max(suavidad,1e-6);
 return min(clamp((v-mn)/s,0.0,1.0),clamp((mx-v)/s,0.0,1.0));
}
fn cualificador_mask(pc:u32,p:vec4<f32>)->f32{
 let c0=src[pc];let c1=src[pc+1u];
 let perceptual=sqrt(max(p.rgb,vec3<f32>(0.0)));
 let hsl=rgb_hsl(perceptual);
 var dh=abs(hsl.x-c0.x);dh=min(dh,1.0-dh);
 let tono=clamp(1.0-(dh-c0.y/2.0)/max(c1.z,1e-6),0.0,1.0);
 return tono*banda(hsl.y,c0.z,c0.w,c1.z)*banda(hsl.z,c1.x,c1.y,c1.z);
}
fn ventana_mask(forma:f32,feather:f32,v:vec4<f32>,uv:vec2<f32>)->f32{
 if(forma==2.0){
  let valor=select(uv.y,uv.x,v.z!=0.0);
  return clamp((valor-v.x)/(v.y-v.x),0.0,1.0);
 }
 var d=0.0;
 if(forma==1.0){
  d=max(abs(uv.x-v.x)/v.z,abs(uv.y-v.y)/v.w);
 }else{
  let q=vec2<f32>((uv.x-v.x)/v.z,(uv.y-v.y)/v.w);
  d=length(q);
 }
 return clamp(1.0-(d-1.0)/max(feather,1e-6),0.0,1.0);
}
fn mascara_programa(pc:u32,p:vec4<f32>,uv:vec2<f32>)->f32{
 // Instrucción 20: cabecera + cualificador(2) + ventana(1).
 let cab=src[pc];let flags=u32(cab.y);
 var m=1.0;
 if((flags&1u)!=0u){m*=cualificador_mask(pc+1u,p);}
 if((flags&2u)!=0u){m*=ventana_mask(cab.z,cab.w,src[pc+3u],uv);}
 if((flags&4u)!=0u){return 1.0-m;}
 return m;
}
fn programa_apply(b0:vec4<f32>,uv:vec2<f32>)->vec4<f32>{
 // p.pad = desplazamiento; src[pad].x = vec4 del programa.
 let inicio=p.pad+1u;let fin=inicio+u32(src[p.pad].x);
 var actual=b0;var pc=inicio;
 loop{
  if(pc>=fin){break;}
  let cab=src[pc];let op=u32(cab.x);
  switch op {
   case 0u:{actual=vec4<f32>(actual.rgb*cab.y,actual.a);pc+=1u;}
   case 1u:{
    let x=max(actual.rgb*cab.y,vec3<f32>(0.0));
    let y=clamp((x*(2.51*x+vec3<f32>(0.03)))/(x*(2.43*x+vec3<f32>(0.59))+vec3<f32>(0.14)),vec3<f32>(0.0),vec3<f32>(1.0));
    actual=vec4<f32>(y,actual.a);pc+=1u;
   }
   case 2u:{
    var rgb=actual.rgb*src[pc+1u].rgb;
    let luma=dot(rgb,vec3<f32>(0.2126,0.7152,0.0722));
    let luma_p=sqrt(max(luma,0.0));
    var salida=rgb;
    for(var k=0u;k<3u;k++){
     if(rgb[k]>0.0){
      let perceptual=sqrt(rgb[k]);
      let ajustado=(perceptual-0.18)*cab.y+0.18;
      let saturado=luma_p+(ajustado-luma_p)*cab.z;
      salida[k]=max(saturado,0.0)*max(saturado,0.0);
     }
    }
    actual=vec4<f32>(salida,actual.a);pc+=2u;
   }
   case 3u:{
    let capa=src[pc+1u];
    let premult=vec4<f32>(capa.rgb*capa.a,capa.a);
    actual=over_premult(premult,actual,u32(cab.y));pc+=2u;
   }
   case 4u:{actual=primarias_apply(pc+1u,actual);pc+=5u;}
   case 5u:{
    let n0=u32(cab.y);let n1=u32(cab.z);let n2=u32(cab.w);let n3=u32(src[pc+1u].x);
    let base0=pc+2u;let base1=base0+(n0+1u)/2u;let base2=base1+(n1+1u)/2u;let base3=base2+(n2+1u)/2u;
    let perceptual=sqrt(max(actual.rgb,vec3<f32>(0.0)));
    let hsl=rgb_hsl(perceptual);
    var h2=curva_eval(base0,n0,hsl.x)%1.0;if(h2<0.0){h2+=1.0;}
    let s2=clamp(hsl.y*curva_eval(base1,n1,hsl.x)*curva_eval(base3,n3,clamp(hsl.z,0.0,1.0)),0.0,1.0);
    let l2=hsl.z*curva_eval(base2,n2,hsl.x);
    let rgb=hsl_rgb(vec3<f32>(h2,s2,l2));
    actual=vec4<f32>(max(rgb,vec3<f32>(0.0))*max(rgb,vec3<f32>(0.0)),actual.a);
    pc=base3+(n3+1u)/2u;
   }
   case 6u:{
    let flags=u32(cab.y);var m=1.0;
    if((flags&1u)!=0u){m*=cualificador_mask(pc+1u,actual);}
    if((flags&2u)!=0u){m*=ventana_mask(cab.z,cab.w,src[pc+3u],uv);}
    if((flags&4u)!=0u){m=1.0-m;}
    if(m>0.0){
     let corregido=primarias_apply(pc+4u,actual);
     actual=mix(actual,corregido,m);
    }
    pc+=8u;
   }
   default:{pc=fin;}
  }
 }
 return actual;
}
