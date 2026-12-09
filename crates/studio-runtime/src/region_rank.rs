//! Bounded native region ranking. Contrast evidence, not semantic detection.
//! Center-surround and integral image principles (independent implementation).
use serde::Serialize;
#[derive(Clone,Debug,Serialize)]
pub struct Candidate{pub bbox:[f32;4],pub score:f32,pub scale_support:usize,pub contrast:f32,pub source:&'static str}
fn iou(a:[f32;4],b:[f32;4])->f32{let x=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.);let y=((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);let i=x*y;i/(a[2]*a[3]+b[2]*b[3]-i).max(1e-9)}
fn quantile(v:&[f32],q:f32)->f32{let mut a=v.to_vec();let i=((a.len()-1)as f32*q)as usize;a.select_nth_unstable_by(i,f32::total_cmp);a[i]}
fn sat(v:&[[f32;3]],w:usize,h:usize)->Vec<[f64;3]>{let mut s=vec![[0.;3];(w+1)*(h+1)];for y in 0..h{let mut row=[0.;3];for x in 0..w{for k in 0..3{row[k]+=v[y*w+x][k]as f64;s[(y+1)*(w+1)+x+1][k]=s[y*(w+1)+x+1][k]+row[k]}}}s}
fn rect(s:&[[f64;3]],w:usize,x0:usize,y0:usize,x1:usize,y1:usize)->[f32;3]{let t=w+1;let n=((x1-x0)*(y1-y0)).max(1)as f64;std::array::from_fn(|k|((s[y1*t+x1][k]-s[y0*t+x1][k]-s[y1*t+x0][k]+s[y0*t+x0][k])/n)as f32)}
fn dist(a:[f32;3],b:[f32;3])->f32{((a[0]-b[0]).powi(2)+(a[1]-b[1]).powi(2)+(a[2]-b[2]).powi(2)).sqrt()}
fn components(map:&[f32],w:usize,h:usize,t:f32)->Vec<([usize;4],usize,f32)>{
 let n=w*h;let mut seen=vec![false;n];let mut out=vec![];
 for i in 0..n{if seen[i]||map[i]<t{continue}let mut q=vec![i];seen[i]=true;let(mut lo_x,mut lo_y,mut hi_x,mut hi_y)=(w,h,0,0);let mut j=0;let mut sum=0.;
 while j<q.len(){let p=q[j];j+=1;let x=p%w;let y=p/w;lo_x=lo_x.min(x);lo_y=lo_y.min(y);hi_x=hi_x.max(x);hi_y=hi_y.max(y);sum+=map[p];
 for yy in y.saturating_sub(1)..=(y+1).min(h-1){for xx in x.saturating_sub(1)..=(x+1).min(w-1){let k=yy*w+xx;if !seen[k]&&map[k]>=t{seen[k]=true;q.push(k)}}}}
 let bw=hi_x-lo_x+1;let bh=hi_y-lo_y+1;if j>=6&&bw>=3&&bh>=3&&bw*bh<n*95/100{out.push(([lo_x,lo_y,bw,bh],j,sum/j as f32))}
 }out.sort_by(|a,b|b.2.total_cmp(&a.2));out.truncate(48);out
}
pub fn rank(rgb:&[u8],w:usize,h:usize)->Option<Vec<Candidate>>{
 let n=w.checked_mul(h)?;if w<3||h<3||w.max(h)>384||n.checked_mul(3)?!=rgb.len(){return None}
 // Approximate display-code RGB to linear BT.709; source transfer is separately reported.
 let lut:Vec<f32>=(0..256).map(|x|{let v=x as f32/255.;if v<0.081{v/4.5}else{((v+0.099)/1.099).powf(1./0.45)}}).collect();
 let pix:Vec<_>=rgb.chunks_exact(3).map(|p|{let r=lut[p[0]as usize];let g=lut[p[1]as usize];let b=lut[p[2]as usize];
 let l=(0.41222147*r+0.53633254*g+0.05144599*b).cbrt();let m=(0.2119035*r+0.6806995*g+0.10739696*b).cbrt();let ss=(0.08830246*r+0.28171884*g+0.6299787*b).cbrt();
 [0.21045426*l+0.7936178*m-0.004072047*ss,1.9779985*l-2.4285922*m+0.4505937*ss,0.025904037*l+0.78277177*m-0.80867577*ss]}).collect();
 let s=sat(&pix,w,h);let mean=rect(&s,w,0,0,w,h);let m=w.min(h);let band=(m/12).max(1);let mut bins=[(0usize,[0f64;3]);512];
 for y in 0..h{for x in 0..w{if x>=band&&x<w-band&&y>=band&&y<h-band{continue}let p=pix[y*w+x];let k=|v:f32|((v.clamp(0.,0.9999)*8.)as usize).min(7);let i=k(p[0])*64+k(p[1]+0.5)*8+k(p[2]+0.5);bins[i].0+=1;for k in 0..3{bins[i].1[k]+=p[k]as f64}}}
 let mut centers:Vec<_>=bins.into_iter().filter(|v|v.0>0).collect();centers.sort_by_key(|v|std::cmp::Reverse(v.0));centers.truncate(8);
 let centers:Vec<[f32;3]>=centers.into_iter().map(|(n,v)|v.map(|x|(x/n as f64)as f32)).collect();
 let mut background=Vec::with_capacity(n);let mut global=Vec::with_capacity(n);for &p in &pix{background.push(centers.iter().map(|&c|dist(c,p)).fold(f32::INFINITY,f32::min));global.push(dist(mean,p))}
 if background.iter().chain(&global).copied().fold(0.,f32::max)<0.005{return Some(vec![])}
 let p1=quantile(&background,0.95).max(0.02);let p2=quantile(&global,0.95).max(0.02);
 let norm:Vec<_>=background.iter().zip(&global).map(|(b,g)|0.65*(b/p1).min(1.)+0.35*(g/p2).min(1.)).collect();
 let sal_pixels:Vec<_>=norm.iter().map(|&v|[v,0.,0.]).collect();let sal_sat=sat(&sal_pixels,w,h);let total=rect(&sal_sat,w,0,0,w,h)[0]*n as f32;
 let mut all=vec![];
 let mut add=|bbox:[usize;4],count:usize,c:f32,scale:usize,source:&'static str|{
 let [x,y,bw,bh]=bbox;let area=(bw*bh)as f32/n as f32;if area<0.00015||area>0.95{return}let density=count as f32/(bw*bh)as f32;
 let pad=(bw.min(bh)/5).max(3);let x0=x.saturating_sub(pad);let y0=y.saturating_sub(pad);let x1=(x+bw+pad).min(w);let y1=(y+bh+pad).min(h);
 let inside=rect(&sal_sat,w,x,y,x+bw,y+bh)[0];let outer=rect(&sal_sat,w,x0,y0,x1,y1)[0];let inner_area=(bw*bh)as f32;let outer_area=((x1-x0)*(y1-y0))as f32;
 let ring=(outer*outer_area-inside*inner_area)/(outer_area-inner_area).max(1.);let coverage=inside*inner_area/total.max(1e-6);
 let score=if source=="local_contrast"{0.28*c+0.17*density+0.25*(inside-ring).max(0.)+0.30*coverage}else{0.42*inside+0.28*coverage+0.30*(inside-ring).max(0.)};
 let bbox=[x as f32/w as f32,y as f32/h as f32,bw as f32/w as f32,bh as f32/h as f32];all.push((Candidate{bbox,score,scale_support:1,contrast:c,source},scale));};
 for (k,t) in [0.38,0.52,0.66].into_iter().enumerate(){
 let groups=components(&norm,w,h,t);let mut union=[w,h,0,0];let mut count=0;let mut weight=0.;
 for (b,nc,c) in groups{if nc*125>=n{union[0]=union[0].min(b[0]);union[1]=union[1].min(b[1]);union[2]=union[2].max(b[0]+b[2]);union[3]=union[3].max(b[1]+b[3]);count+=nc;weight+=nc as f32*c;}add(b,nc,c,k,"border_rarity")}
 if count>0{add([union[0],union[1],union[2]-union[0],union[3]-union[1]],count,weight/count as f32,k,"region_union");}}
 for (k,r) in [(m/48).max(2),(m/24).max(3),(m/12).max(4),(m/6).max(6)].into_iter().enumerate(){
 let mut map=vec![0.;n];for y in 0..h{for x in 0..w{let p=pix[y*w+x];let b=rect(&s,w,x.saturating_sub(r),y.saturating_sub(r),(x+r+1).min(w),(y+r+1).min(h));map[y*w+x]=dist(p,b)}}
 let med=quantile(&map,0.5);let deviations:Vec<_>=map.iter().map(|v|(v-med).abs()).collect();let threshold=(med+3.5*quantile(&deviations,0.5).max(0.004)).max(0.025);
 // Use actual component peak, not only the 98th percentile (tiny objects occupy <2%).
 for (b,nc,c) in components(&map,w,h,threshold){let [x,y,bw,bh]=b;let mut peak=0f32;for yy in y..y+bh{for xx in x..x+bw{peak=peak.max(map[yy*w+xx]);}}
 let mut core=[w,h,0,0];let mut core_n=0;for yy in y..y+bh{for xx in x..x+bw{if map[yy*w+xx]>=threshold.max(peak*0.60){core[0]=core[0].min(xx);core[1]=core[1].min(yy);core[2]=core[2].max(xx+1);core[3]=core[3].max(yy+1);core_n+=1;}}}
 if core_n>=6&&core[2]-core[0]>=3&&core[3]-core[1]>=3{add([core[0],core[1],core[2]-core[0],core[3]-core[1]],core_n,(c/threshold/3.).min(1.),k+3,"local_contrast")}else{add(b,nc,(c/threshold/3.).min(1.),k+3,"local_contrast")}
 }}
 all.sort_by(|a,b|b.0.score.total_cmp(&a.0.score));
 let mut kept:Vec<(Candidate,u8)>=vec![];
 for (c,k) in all{if let Some((a,bits))=kept.iter_mut().find(|(a,_)|iou(a.bbox,c.bbox)>=0.55){*bits|=1<<k;a.scale_support=bits.count_ones()as usize;}else{kept.push((c,1<<k));}}
 for (c,_) in &mut kept{c.score=(c.score+0.025*(c.scale_support.saturating_sub(1))as f32).min(1.);}
 kept.sort_by(|a,b|b.0.score.total_cmp(&a.0.score));kept.truncate(8);Some(kept.into_iter().map(|x|x.0).collect())
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn flat_and_small(){let(w,h)=(384,256);let mut a=vec![90;w*h*3];assert!(rank(&a,w,h).unwrap().is_empty());for y in 77..89{for x in 230..242{a[(y*w+x)*3..(y*w+x)*3+3].copy_from_slice(&[230,50,100]);}}let r=rank(&a,w,h).unwrap();assert!(r.iter().any(|p|iou(p.bbox,[230./384.,77./256.,12./384.,12./256.])>=0.5));assert!(r.len()<=8);}
}
