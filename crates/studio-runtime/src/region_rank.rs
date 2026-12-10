//! Bounded native region ranking. Contrast evidence, not semantic detection.
//! Center-surround and integral image principles (independent implementation).
use serde::Serialize;
#[derive(Clone,Debug,Serialize)]
pub struct Candidate{pub bbox:[f32;4],pub score:f32,pub scale_support:usize,pub contrast:f32,pub source:&'static str,pub geometry:Option<RegionGeometry>}
#[derive(Clone,Debug,Serialize)]
pub struct RegionGeometry{pub support_grid:[usize;2],pub support_pixels:usize,pub area_fraction:f64,pub box_fill:f64,pub centroid:[f64;2],pub covariance_px:[[f64;2];2],pub axis_deg:Option<f64>,pub ellipse_area_fraction:f64,pub ellipse_support_ratio:f64,pub perimeter_px:usize,pub frame_contact:bool,pub mean_oklab:[f64;3],pub hue_hist:[f64;12],pub achromatic_fraction:f64}
fn geometry(indices:&[usize],bbox:[f32;4],pix:&[[f32;3]],w:usize,h:usize)->RegionGeometry{
 let n=indices.len();let den=n.max(1)as f64;let mut sums=[0f64;5];let mut color=[0.;3];let mut hue=[0.;12];let mut achromatic=0usize;let mut mask=vec![false;w*h];let mut contact=false;
 for &i in indices{mask[i]=true;let(x,y)=(i%w,i/w);contact|=x==0||y==0||x+1==w||y+1==h;let(a,b)=(x as f64+0.5,y as f64+0.5);sums[0]+=a;sums[1]+=b;sums[2]+=a*a;sums[3]+=a*b;sums[4]+=b*b;let p=pix[i];for k in 0..3{color[k]+=p[k]as f64/den}let c=p[1].hypot(p[2]);if c<0.025{achromatic+=1}else{let bin=((p[2].atan2(p[1]).rem_euclid(std::f32::consts::TAU)/std::f32::consts::TAU*12.)as usize).min(11);hue[bin]+=1./den}}
 let(x,y)=(sums[0]/den,sums[1]/den);let a=(sums[2]/den-x*x).max(0.);let b=sums[3]/den-x*y;let d=(sums[4]/den-y*y).max(0.);let disc=(a-d).hypot(2.*b);let hi=(a+d+disc)/2.;let lo=((a+d-disc)/2.).max(0.);let ellipse=4.*std::f64::consts::PI*(hi*lo).sqrt();
 let mut perimeter=0;for &i in indices{let(x,y)=(i%w,i/w);perimeter+=usize::from(x==0||!mask[i-1])+usize::from(x+1==w||!mask[i+1])+usize::from(y==0||!mask[i-w])+usize::from(y+1==h||!mask[i+w]);}
 RegionGeometry{support_grid:[w,h],support_pixels:n,area_fraction:n as f64/(w*h)as f64,box_fill:(n as f64/((bbox[2]as f64*bbox[3]as f64*w as f64*h as f64).max(1.))).clamp(0.,1.),centroid:[x/w as f64,y/h as f64],covariance_px:[[a,b],[b,d]],axis_deg:if hi>1e-8&&disc/hi>0.12{Some((0.5*(2.*b).atan2(a-d)).to_degrees())}else{None},ellipse_area_fraction:ellipse/(w*h)as f64,ellipse_support_ratio:ellipse/den,perimeter_px:perimeter,frame_contact:contact,mean_oklab:color,hue_hist:hue,achromatic_fraction:achromatic as f64/den}
}
fn iou(a:[f32;4],b:[f32;4])->f32{let x=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.);let y=((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);let i=x*y;i/(a[2]*a[3]+b[2]*b[3]-i).max(1e-9)}
fn quantile(v:&[f32],q:f32)->f32{let mut a=v.to_vec();let i=((a.len()-1)as f32*q)as usize;a.select_nth_unstable_by(i,f32::total_cmp);a[i]}
fn sat(v:&[[f32;3]],w:usize,h:usize)->Vec<[f64;3]>{let mut s=vec![[0.;3];(w+1)*(h+1)];for y in 0..h{let mut row=[0.;3];for x in 0..w{for k in 0..3{row[k]+=v[y*w+x][k]as f64;s[(y+1)*(w+1)+x+1][k]=s[y*(w+1)+x+1][k]+row[k]}}}s}
fn rect(s:&[[f64;3]],w:usize,x0:usize,y0:usize,x1:usize,y1:usize)->[f32;3]{let t=w+1;let n=((x1-x0)*(y1-y0)).max(1)as f64;std::array::from_fn(|k|((s[y1*t+x1][k]-s[y0*t+x1][k]-s[y1*t+x0][k]+s[y0*t+x0][k])/n)as f32)}
fn dist2(a:[f32;3],b:[f32;3])->f32{let x=a[0]-b[0];let y=a[1]-b[1];let z=a[2]-b[2];x*x+y*y+z*z}
fn dist(a:[f32;3],b:[f32;3])->f32{dist2(a,b).sqrt()}
fn components(map:&[f32],w:usize,h:usize,t:f32)->Vec<([usize;4],Vec<usize>,f32)>{
 let n=w*h;let mut seen=vec![false;n];let mut out=vec![];
 for i in 0..n{if seen[i]||map[i]<t{continue}let mut q=vec![i];seen[i]=true;let(mut lo_x,mut lo_y,mut hi_x,mut hi_y)=(w,h,0,0);let mut j=0;let mut sum=0.;
 while j<q.len(){let p=q[j];j+=1;let x=p%w;let y=p/w;lo_x=lo_x.min(x);lo_y=lo_y.min(y);hi_x=hi_x.max(x);hi_y=hi_y.max(y);sum+=map[p];
 for yy in y.saturating_sub(1)..=(y+1).min(h-1){for xx in x.saturating_sub(1)..=(x+1).min(w-1){let k=yy*w+xx;if !seen[k]&&map[k]>=t{seen[k]=true;q.push(k)}}}}
 let bw=hi_x-lo_x+1;let bh=hi_y-lo_y+1;if j>=6&&bw>=3&&bh>=3&&bw*bh<n*95/100{out.push(([lo_x,lo_y,bw,bh],q,sum/j as f32))}
 }out.sort_by(|a,b|b.2.total_cmp(&a.2));out.truncate(48);out
}
pub fn rank(rgb:&[u8],w:usize,h:usize)->Option<Vec<Candidate>>{rank_limit(rgb,w,h,8)}
fn rank_limit(rgb:&[u8],w:usize,h:usize,limit:usize)->Option<Vec<Candidate>>{rank_impl(rgb,w,h,limit,false)}
fn rank_impl(rgb:&[u8],w:usize,h:usize,limit:usize,morph:bool)->Option<Vec<Candidate>>{
 let n=w.checked_mul(h)?;if w<3||h<3||w.max(h)>384||n.checked_mul(3)?!=rgb.len(){return None}
 // Approximate display-code RGB to linear BT.709; source transfer is separately reported.
 let lut:Vec<f32>=(0..256).map(|x|{let v=x as f32/255.;if v<0.081{v/4.5}else{((v+0.099)/1.099).powf(1./0.45)}}).collect();
 let pix:Vec<_>=rgb.chunks_exact(3).map(|p|{let r=lut[p[0]as usize];let g=lut[p[1]as usize];let b=lut[p[2]as usize];
 let l=(0.41222147*r+0.53633254*g+0.05144599*b).cbrt();let m=(0.2119035*r+0.6806995*g+0.10739696*b).cbrt();let ss=(0.08830246*r+0.28171884*g+0.6299787*b).cbrt();
 [0.21045426*l+0.7936178*m-0.004072047*ss,1.9779985*l-2.4285922*m+0.4505937*ss,0.025904037*l+0.78277177*m-0.80867577*ss]}).collect();
 let pix=if morph{smooth5(&pix,w,h)}else{pix};
 let s=sat(&pix,w,h);let mean=rect(&s,w,0,0,w,h);let m=w.min(h);let band=(m/12).max(1);let mut bins=[(0usize,[0f64;3]);512];
 for y in 0..h{for x in 0..w{if x>=band&&x<w-band&&y>=band&&y<h-band{continue}let p=pix[y*w+x];let k=|v:f32|((v.clamp(0.,0.9999)*8.)as usize).min(7);let i=k(p[0])*64+k(p[1]+0.5)*8+k(p[2]+0.5);bins[i].0+=1;for k in 0..3{bins[i].1[k]+=p[k]as f64}}}
 let mut centers:Vec<_>=bins.into_iter().filter(|v|v.0>0).collect();centers.sort_by_key(|v|std::cmp::Reverse(v.0));centers.truncate(8);
 let centers:Vec<[f32;3]>=centers.into_iter().map(|(n,v)|v.map(|x|(x/n as f64)as f32)).collect();
 let mut background=Vec::with_capacity(n);let mut global=Vec::with_capacity(n);for &p in &pix{background.push(centers.iter().map(|&c|dist2(c,p)).fold(f32::INFINITY,f32::min).sqrt());global.push(dist(mean,p))}
 if background.iter().chain(&global).copied().fold(0.,f32::max)<0.005{return Some(vec![])}
 let p1=quantile(&background,0.95).max(0.02);let p2=quantile(&global,0.95).max(0.02);
 let norm:Vec<_>=background.iter().zip(&global).map(|(b,g)|0.65*(b/p1).min(1.)+0.35*(g/p2).min(1.)).collect();
 let sal_pixels:Vec<_>=norm.iter().map(|&v|[v,0.,0.]).collect();let sal_sat=sat(&sal_pixels,w,h);let total=rect(&sal_sat,w,0,0,w,h)[0]*n as f32;
 let edges=if morph{edge_groups(&pix,w,h)}else{vec![]};
 let mut all=vec![];
 let mut add=|bbox:[usize;4],support:Vec<usize>,c:f32,scale:usize,source:&'static str|{
 let count=support.len();
 let [x,y,bw,bh]=bbox;let area=(bw*bh)as f32/n as f32;if area<0.00015||area>0.95{return}let density=count as f32/(bw*bh)as f32;
 let pad=(bw.min(bh)/5).max(3);let x0=x.saturating_sub(pad);let y0=y.saturating_sub(pad);let x1=(x+bw+pad).min(w);let y1=(y+bh+pad).min(h);
 let inside=rect(&sal_sat,w,x,y,x+bw,y+bh)[0];let outer=rect(&sal_sat,w,x0,y0,x1,y1)[0];let inner_area=(bw*bh)as f32;let outer_area=((x1-x0)*(y1-y0))as f32;
 let ring=(outer*outer_area-inside*inner_area)/(outer_area-inner_area).max(1.);let coverage=inside*inner_area/total.max(1e-6);
 let mut score=if source=="local_contrast"{0.28*c+0.17*density+0.25*(inside-ring).max(0.)+0.30*coverage}else{0.42*inside+0.28*coverage+0.30*(inside-ring).max(0.)};
 if morph{score=(score+0.08*edge_evidence(bbox,&edges)).clamp(0.,1.);}
 let bbox=[x as f32/w as f32,y as f32/h as f32,bw as f32/w as f32,bh as f32/h as f32];all.push((Candidate{bbox,score,scale_support:1,contrast:c,source,geometry:None},scale,support));};
 for (k,t) in [0.38,0.52,0.66].into_iter().enumerate(){
 let closed=if morph{Some(close(&norm,w,h,t,2))}else{None};
 let groups=components(closed.as_deref().unwrap_or(&norm),w,h,if morph{0.5}else{t});let mut union=[w,h,0,0];let mut support=vec![];let mut weight=0.;
 for (b,indices,c) in groups{let indices:Vec<_>=if morph{indices.into_iter().filter(|&i|norm[i]>=t).collect()}else{indices};if indices.len()<6{continue}let c=if morph{indices.iter().map(|&i|norm[i]).sum::<f32>()/indices.len()as f32}else{c};let nc=indices.len();if nc*125>=n{union[0]=union[0].min(b[0]);union[1]=union[1].min(b[1]);union[2]=union[2].max(b[0]+b[2]);union[3]=union[3].max(b[1]+b[3]);support.extend_from_slice(&indices);weight+=nc as f32*c;}add(b,indices,c,k,"border_rarity")}
 if !support.is_empty(){let count=support.len();add([union[0],union[1],union[2]-union[0],union[3]-union[1]],support,weight/count as f32,k,"region_union");}}
 for (k,r) in [(m/48).max(2),(m/24).max(3),(m/12).max(4),(m/6).max(6)].into_iter().enumerate(){
 let mut map=vec![0.;n];for y in 0..h{for x in 0..w{let p=pix[y*w+x];let b=rect(&s,w,x.saturating_sub(r),y.saturating_sub(r),(x+r+1).min(w),(y+r+1).min(h));map[y*w+x]=dist(p,b)}}
 let med=quantile(&map,0.5);let deviations:Vec<_>=map.iter().map(|v|(v-med).abs()).collect();let threshold=(med+3.5*quantile(&deviations,0.5).max(0.004)).max(0.025);
 // Use actual component peak, not only the 98th percentile (tiny objects occupy <2%).
 for (b,indices,c) in components(&map,w,h,threshold){let peak=indices.iter().map(|&i|map[i]).fold(0.,f32::max);
 let mut core=[w,h,0,0];let mut selected=vec![];for &i in &indices{if map[i]>=threshold.max(peak*0.60){let(xx,yy)=(i%w,i/w);core[0]=core[0].min(xx);core[1]=core[1].min(yy);core[2]=core[2].max(xx+1);core[3]=core[3].max(yy+1);selected.push(i)}}
 if selected.len()>=6&&core[2]-core[0]>=3&&core[3]-core[1]>=3{add([core[0],core[1],core[2]-core[0],core[3]-core[1]],selected,(c/threshold/3.).min(1.),k+3,"local_contrast")}else{add(b,indices,(c/threshold/3.).min(1.),k+3,"local_contrast")}
 }}
 if morph{for (b,ids,_) in edges.iter().take(24){let [x,y,bw,bh]=*b;let support:Vec<_>=(y..y+bh).flat_map(|yy|(x..x+bw).map(move|xx|yy*w+xx)).filter(|&i|norm[i]>=0.38).collect();if support.len()>=6&&ids.len()>=6{let c=support.iter().map(|&i|norm[i]).sum::<f32>()/support.len()as f32;add(*b,support,c,7,"contour_proposal");}}}
 all.sort_by(|a,b|b.0.score.total_cmp(&a.0.score));
 let mut kept:Vec<(Candidate,u8,Vec<usize>)>=vec![];
 for (c,k,indices) in all{if let Some((a,bits,_))=kept.iter_mut().find(|(a,_,_)|iou(a.bbox,c.bbox)>=0.55){*bits|=1<<k;a.scale_support=bits.count_ones()as usize;}else{kept.push((c,1<<k,indices));}}
 for (c,_,_) in &mut kept{c.score=(c.score+0.025*(c.scale_support.saturating_sub(1))as f32).min(1.);}
 kept.sort_by(|a,b|b.0.score.total_cmp(&a.0.score));kept.truncate(limit);Some(kept.into_iter().map(|(mut c,_,indices)|{c.geometry=Some(geometry(&indices,c.bbox,&pix,w,h));c}).collect())
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn flat_and_small(){let(w,h)=(384,256);let mut a=vec![90;w*h*3];assert!(rank(&a,w,h).unwrap().is_empty());for y in 77..89{for x in 230..242{a[(y*w+x)*3..(y*w+x)*3+3].copy_from_slice(&[230,50,100]);}}let r=rank(&a,w,h).unwrap();assert!(r.iter().any(|p|iou(p.bbox,[230./384.,77./256.,12./384.,12./256.])>=0.5));assert!(r.len()<=8);}
}

#[cfg(test)]mod geometry_tests{use super::*;#[test]fn holes_are_not_filled_by_extrapolation(){let(w,h)=(20,20);let pix=vec![[0.6,0.1,0.];w*h];let indices:Vec<_>=(4..12).flat_map(|y|(4..12).filter_map(move|x|(!(6..10).contains(&x)||!(6..10).contains(&y)).then_some(y*w+x))).collect();let g=geometry(&indices,[0.2,0.2,0.4,0.4],&pix,w,h);assert_eq!(g.support_pixels,48);assert!((g.area_fraction-0.12).abs()<1e-9);assert!((g.box_fill-0.75).abs()<1e-6);assert_eq!(g.perimeter_px,48);assert_eq!(g.centroid,[0.4,0.4]);assert!(!g.frame_contact);assert!((g.hue_hist[0]-1.).abs()<1e-9);}}

/// Selective route: coarse global classification, at most two local refinements.
/// Expanded candidate pool, geometry-aware reranking and at most two refinements.
/// A tile cannot invent global identity; only compatible boxes may replace coarse boxes.
pub fn selective_experimental(rgb:&[u8],w:usize,h:usize,low:&[u8],lw:usize,lh:usize)->Option<(Vec<Candidate>,usize)>{
 if w!=2*lw||h!=2*lh||w.max(h)>384||rgb.len()!=w*h*3{return None}
 let mut candidates=rank_limit(low,lw,lh,24)?;let mut tiles=0;
 for c in &mut candidates{c.score=spatial_score(c);}
 candidates.sort_by(|a,b|b.score.total_cmp(&a.score));
 let margin=if candidates.len()>1{candidates[0].score-candidates[1].score}else{1.};
 for c in candidates.iter_mut().take(2){
 let b=c.bbox;let area=b[2]*b[3];
 if !(area<=0.08||margin<0.08||c.scale_support<2){continue}
 let cx=(b[0]+b[2]*0.5)*w as f32;let cy=(b[1]+b[3]*0.5)*h as f32;
 let tw=((b[2]*w as f32*1.8).ceil()as usize).clamp(24,192).min(w);
 let th=((b[3]*h as f32*1.8).ceil()as usize).clamp(24,192).min(h);
 let x0=((cx-tw as f32/2.).round().max(0.)as usize).min(w-tw);let y0=((cy-th as f32/2.).round().max(0.)as usize).min(h-th);
 let mut tile=Vec::with_capacity(tw*th*3);for y in y0..y0+th{tile.extend_from_slice(&rgb[(y*w+x0)*3..(y*w+x0+tw)*3]);}
 tiles+=1;let refined=rank(&tile,tw,th)?;
 let mapped=refined.into_iter().filter_map(|mut q|{let g=q.geometry.as_mut()?;if g.frame_contact{return None}
 q.bbox=[(x0 as f32+q.bbox[0]*tw as f32)/w as f32,(y0 as f32+q.bbox[1]*th as f32)/h as f32,q.bbox[2]*tw as f32/w as f32,q.bbox[3]*th as f32/h as f32];
 let overlap=iou(b,q.bbox);if overlap<0.55{return None}
 let ratio=tw as f64*th as f64/(w*h)as f64;g.area_fraction*=ratio;g.ellipse_area_fraction*=ratio;g.support_grid=[w,h];g.centroid=[(x0 as f64+g.centroid[0]*tw as f64)/w as f64,(y0 as f64+g.centroid[1]*th as f64)/h as f64];
 Some((q,overlap))}).max_by(|a,b|a.1.total_cmp(&b.1));
 if let Some((mut q,_))=mapped{q.score=(0.65*c.score+0.20*spatial_score(&q)+0.15*iou(b,q.bbox)).clamp(0.,1.);q.scale_support=q.scale_support.max(c.scale_support);q.source="selective_refinement";*c=q;}
 }
 candidates.sort_by(|a,b|b.score.total_cmp(&a.score));
 let mut selected:Vec<Candidate>=Vec::with_capacity(8);
 for c in candidates{if selected.iter().all(|p|iou(c.bbox,p.bbox)<0.75){selected.push(c);if selected.len()==8{break}}}
 Some((selected,tiles))
}

// Bound the contribution of salience; geometry and cross-scale support are independent cues.
// No category, target annotation, or ground truth enters this heuristic.
fn spatial_score(c:&Candidate)->f32{
 let Some(g)=&c.geometry else{return c.score};
 let compact=(4.*std::f64::consts::PI*g.support_pixels as f64/(g.perimeter_px.max(1)as f64).powi(2)).clamp(0.,1.)as f32;
 let persistence=(c.scale_support.min(4)as f32)/4.;
 let fill=g.box_fill.clamp(0.,1.)as f32;
 let union_penalty=if c.source=="region_union"{0.08*(1.-fill)}else{0.};
 (0.68*c.score+0.12*persistence+0.10*fill+0.10*compact-union_penalty).clamp(0.,1.)
}

#[cfg(test)]mod selective_tests{use super::*;#[test]fn bounded_refinement_preserves_priority_and_grid(){let(w,h,lw,lh)=(384,256,192,128);let mut a=vec![40;w*h*3];let mut b=vec![40;lw*lh*3];for y in 60..84{for x in 100..124{a[(y*w+x)*3..(y*w+x)*3+3].copy_from_slice(&[230,50,110]);}}for y in 30..42{for x in 50..62{b[(y*lw+x)*3..(y*lw+x)*3+3].copy_from_slice(&[230,50,110]);}}let(q,tiles)=selective_experimental(&a,w,h,&b,lw,lh).unwrap();assert!(tiles<=2);assert!(q.len()<=8);assert!(q.iter().any(|p|iou(p.bbox,[100./384.,60./256.,24./384.,24./256.])>=0.5));assert!(q.windows(2).all(|p|p[0].score>=p[1].score));for x in &q{let g=x.geometry.as_ref().unwrap();assert!(g.support_grid==[w,h]||g.support_grid==[lw,lh]);}}}

pub fn rank_ppm(path:&std::path::Path)->Result<serde_json::Value,Box<dyn std::error::Error+Send+Sync>>{
 use sha2::{Sha256,Digest};if std::fs::metadata(path)?.len()>196800{return Err("PPM budget".into())}
 let raw=std::fs::read(path)?;let mut parts=raw.splitn(4,|&v|v==b'\n');
 if parts.next()!=Some(b"P6".as_slice()){return Err("Expected P6".into())}
 let dimensions=std::str::from_utf8(parts.next().ok_or("Missing dimensions")?)?.split_whitespace().map(str::parse::<usize>).collect::<Result<Vec<_>,_>>()?;
 if dimensions.len()!=2||dimensions.iter().any(|&v|!(3..=192).contains(&v))||parts.next()!=Some(b"255".as_slice()){return Err("Invalid PPM geometry".into())}
 let(w,h)=(dimensions[0],dimensions[1]);let rgb=parts.next().ok_or("Missing pixels")?;let regions=rank(rgb,w,h).ok_or("Invalid PPM raster")?;
 Ok(serde_json::json!({"schema":1,"provider":"native_rank","grid":[w,h],"input_a_sha256":format!("{:x}",Sha256::digest(&raw)),"ranked_regions":regions,"scope":"exact same PPM bytes; contrast proposal, not semantic identity"}))
}

#[cfg(test)]mod r12_rank_tests{use super::*;#[test]fn score_is_bounded_and_prefers_connected_support(){let pix=vec![[0.5,0.,0.];400];let dense:Vec<_>=(4..12).flat_map(|y|(4..12).map(move|x|y*20+x)).collect();let sparse=vec![84,85,86,224,225,226];let make=|indices:&[usize]|Candidate{bbox:[0.2,0.2,0.4,0.4],score:0.5,scale_support:2,contrast:0.5,source:"region_union",geometry:Some(geometry(indices,[0.2,0.2,0.4,0.4],&pix,20,20))};assert!(spatial_score(&make(&dense))>spatial_score(&make(&sparse)));assert!((0. ..=1.).contains(&spatial_score(&make(&dense))));}}

/// R11 certified baseline; do not promote the experimental ranking after its regression.
pub fn selective(rgb:&[u8],w:usize,h:usize,low:&[u8],lw:usize,lh:usize)->Option<(Vec<Candidate>,usize)>{
 if w!=2*lw||h!=2*lh||w.max(h)>384||rgb.len()!=w*h*3{return None}
 let mut candidates=rank(low,lw,lh)?;let mut tiles=0;
 let margin=if candidates.len()>1{candidates[0].score-candidates[1].score}else{1.};
 for c in candidates.iter_mut().take(2){
 let b=c.bbox;let area=b[2]*b[3];
 if !(area<=0.08||margin<0.08||c.scale_support<2){continue}
 let cx=(b[0]+b[2]*0.5)*w as f32;let cy=(b[1]+b[3]*0.5)*h as f32;
 let tw=((b[2]*w as f32*1.8).ceil()as usize).clamp(24,192).min(w);
 let th=((b[3]*h as f32*1.8).ceil()as usize).clamp(24,192).min(h);
 let x0=((cx-tw as f32/2.).round().max(0.)as usize).min(w-tw);let y0=((cy-th as f32/2.).round().max(0.)as usize).min(h-th);
 let mut tile=Vec::with_capacity(tw*th*3);for y in y0..y0+th{tile.extend_from_slice(&rgb[(y*w+x0)*3..(y*w+x0+tw)*3]);}
 tiles+=1;let refined=rank(&tile,tw,th)?;
 let mapped=refined.into_iter().filter_map(|mut q|{let g=q.geometry.as_mut()?;if g.frame_contact{return None}
 q.bbox=[(x0 as f32+q.bbox[0]*tw as f32)/w as f32,(y0 as f32+q.bbox[1]*th as f32)/h as f32,q.bbox[2]*tw as f32/w as f32,q.bbox[3]*th as f32/h as f32];
 let overlap=iou(b,q.bbox);if overlap<0.55{return None}
 let ratio=tw as f64*th as f64/(w*h)as f64;g.area_fraction*=ratio;g.ellipse_area_fraction*=ratio;g.support_grid=[w,h];g.centroid=[(x0 as f64+g.centroid[0]*tw as f64)/w as f64,(y0 as f64+g.centroid[1]*th as f64)/h as f64];
 Some((q,overlap))}).max_by(|a,b|a.1.total_cmp(&b.1));
 if let Some((mut q,_))=mapped{q.score=c.score;q.source="selective_refinement";*c=q;}
 }
 Some((candidates,tiles))
}


// Separable binomial smoothing; evidence-only, never modifies an applied mask.
fn smooth5(p:&[[f32;3]],w:usize,h:usize)->Vec<[f32;3]>{
 let kernel=[1.,4.,6.,4.,1.];let mut tmp=vec![[0.;3];p.len()];let mut out=tmp.clone();
 for y in 0..h{for x in 0..w{for k in 0..5{let xx=(x as isize+k as isize-2).clamp(0,w as isize-1)as usize;for c in 0..3{tmp[y*w+x][c]+=p[y*w+xx][c]*kernel[k]/16.;}}}}
 for y in 0..h{for x in 0..w{for k in 0..5{let yy=(y as isize+k as isize-2).clamp(0,h as isize-1)as usize;for c in 0..3{out[y*w+x][c]+=tmp[yy*w+x][c]*kernel[k]/16.;}}}}out
}
fn close(map:&[f32],w:usize,h:usize,t:f32,r:usize)->Vec<f32>{
 fn pass(v:&[f32],w:usize,h:usize,r:usize,dilate:bool)->Vec<f32>{
  let mut s=vec![0u32;(w+1)*(h+1)];let stride=w+1;
  for y in 0..h{let mut row=0;for x in 0..w{row+=u32::from(v[y*w+x]>=0.5);s[(y+1)*stride+x+1]=s[y*stride+x+1]+row;}}
  let mut out=vec![0.;w*h];for y in 0..h{for x in 0..w{let x0=x.saturating_sub(r);let y0=y.saturating_sub(r);let x1=(x+r+1).min(w);let y1=(y+r+1).min(h);
   let n=s[y1*stride+x1]+s[y0*stride+x0]-s[y0*stride+x1]-s[y1*stride+x0];let area=((x1-x0)*(y1-y0))as u32;
   out[y*w+x]=if (dilate&&n>0)||(!dilate&&n==area){1.}else{0.};}}out
 }
 let binary:Vec<_>=map.iter().map(|&x|if x>=t{1.}else{0.}).collect();pass(&pass(&binary,w,h,r,true),w,h,r,false)
}
fn edge_groups(p:&[[f32;3]],w:usize,h:usize)->Vec<([usize;4],Vec<usize>,f32)>{
 let mut g=vec![0.;w*h];for y in 1..h-1{for x in 1..w-1{let i=y*w+x;g[i]=(dist2(p[i-1],p[i+1])+dist2(p[i-w],p[i+w])).sqrt();}}
 let t=quantile(&g,0.85).max(0.035);let closed=close(&g,w,h,t,1);
 components(&closed,w,h,0.5).into_iter().filter_map(|(b,ids,_)|{let q:Vec<_>=ids.into_iter().filter(|&i|g[i]>=t).collect();if q.len()<6{return None}let strength=q.iter().map(|&i|g[i]).sum::<f32>();Some((b,q,strength))}).collect()
}
// Edge Boxes-inspired containment evidence; not the full published algorithm.
fn edge_evidence(b:[usize;4],groups:&[([usize;4],Vec<usize>,f32)])->f32{
 let [x,y,w,h]=b;let mut good=0.;let mut bad=0.;
 for (g,_,s) in groups{let [a,b,c,d]=*g;let intersection=(x+w).min(a+c).saturating_sub(x.max(a))*(y+h).min(b+d).saturating_sub(y.max(b));if intersection==0{continue}
  if a>=x&&b>=y&&a+c<=x+w&&b+d<=y+h{good+=s}else{bad+=s*(intersection as f32/(c*d).max(1)as f32)}
 }(good-bad)/(good+bad+1e-6)
}
/// Research route: contrast and morphology propose independently; geometry
/// arbitrates without ground truth. Baseline and alternate scores not conflated.
pub fn selective_sandwich(rgb:&[u8],w:usize,h:usize,low:&[u8],lw:usize,lh:usize)->Option<(Vec<Candidate>,usize)>{
 let (base,tiles)=selective(rgb,w,h,low,lw,lh)?;let morph=rank_impl(low,lw,lh,16,true)?;
 if base.is_empty(){return Some((morph.into_iter().take(8).collect(),tiles))}
 let mut out=base.clone();
 if let Some(m)=morph.first(){if iou(m.bbox,base[0].bbox)<0.5{
  if let Some((i,_))=base.iter().enumerate().skip(1).filter(|(_,p)|iou(m.bbox,p.bbox)>=0.5).max_by(|(_,a),(_,b)|iou(m.bbox,a.bbox).total_cmp(&iou(m.bbox,b.bbox))){
   let mut c=out.remove(i);c.source="sandwich_agreement";out.insert(0,c);
  }
 }}
 let mut selected=Vec::with_capacity(8);for i in 0..out.len().max(morph.len()){
  for c in [out.get(i),morph.get(i)].into_iter().flatten(){if selected.iter().all(|p:&Candidate|iou(c.bbox,p.bbox)<0.75){selected.push(c.clone());if selected.len()==8{return Some((selected,tiles))}}}
 }Some((selected,tiles))
}
#[cfg(test)]mod sandwich_tests{use super::*;
 #[test]fn closure_connects_without_erasing_original_support(){let(w,h)=(20,20);let mut m=vec![0.;w*h];for y in 5..15{for x in 5..15{if x!=10{m[y*w+x]=1.;}}}let c=close(&m,w,h,0.5,1);assert_eq!(c[10*w+10],1.);assert_eq!(m[10*w+10],0.);assert_eq!(c[0],0.);}
 #[test]fn edge_containment_prefers_enclosed(){let e=vec![([5,5,5,5],vec![0;6],2.)];assert!(edge_evidence([4,4,8,8],&e)>0.9);assert!(edge_evidence([7,7,8,8],&e)<0.);}
 #[test]fn flat_and_bounded(){let a=vec![90;64*48*3];let b=vec![90;32*24*3];assert!(selective_sandwich(&a,64,48,&b,32,24).unwrap().0.is_empty());}
}

/// Compare both native selectors on identical independent high raster.
pub fn sandwich_ppm(path:&std::path::Path)->Result<serde_json::Value,Box<dyn std::error::Error+Send+Sync>>{
 use sha2::{Sha256,Digest};if std::fs::metadata(path)?.len()>450000{return Err("PPM budget".into())}
 let raw=std::fs::read(path)?;let mut parts=raw.splitn(4,|&v|v==b'\n');
 if parts.next()!=Some(b"P6".as_slice()){return Err("Expected P6".into())}
 let dims=std::str::from_utf8(parts.next().ok_or("Missing dimensions")?)?.split_whitespace().map(str::parse::<usize>).collect::<Result<Vec<_>,_>>()?;
 if dims.len()!=2||dims.iter().any(|&v|!(6..=384).contains(&v)||v%2!=0)||parts.next()!=Some(b"255".as_slice()){return Err("Invalid even PPM geometry".into())}
 let(w,h)=(dims[0],dims[1]);let rgb=parts.next().ok_or("Missing pixels")?;if rgb.len()!=w*h*3{return Err("Invalid raster length".into())}
 let(lw,lh)=(w/2,h/2);let mut low=vec![0u8;lw*lh*3];for y in 0..lh{for x in 0..lw{for k in 0..3{let i=(y*2*w+x*2)*3+k;low[(y*lw+x)*3+k]=((rgb[i]as u16+rgb[i+3]as u16+rgb[i+w*3]as u16+rgb[i+w*3+3]as u16+2)/4)as u8;}}}
 let t=std::time::Instant::now();let (base,_)=selective(rgb,w,h,&low,lw,lh).ok_or("Baseline ranking")?;let base_ms=t.elapsed().as_secs_f64()*1000.;
 let t=std::time::Instant::now();let (candidate,_)=selective_sandwich(rgb,w,h,&low,lw,lh).ok_or("Sandwich ranking")?;let sandwich_ms=t.elapsed().as_secs_f64()*1000.;
 Ok(serde_json::json!({"schema":1,"input_a_sha256":format!("{:x}",Sha256::digest(&raw)),"grid":[w,h],"low_grid":[lw,lh],"baseline":base,"sandwich":candidate,"baseline_ms":base_ms,"sandwich_ms":sandwich_ms,"scope":"same independent image bytes; contrast targets only, no semantic identity"}))
}
