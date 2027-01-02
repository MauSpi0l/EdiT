//! Original parameter-set prefix parser. Not a full conformance validator.
//! Syntax reference: ITU-T H.264 (08/2024), H.265 (01/2026), section 7.
use crate::native_nal::{self,Bits,Codec};
use douno_core::Result;
#[derive(Debug,PartialEq,Eq)]pub struct Sequence{
 pub id:u32,pub vps:Option<u8>,pub profile:u8,pub level:u8,pub chroma:u32,
 pub luma_bits:u32,pub chroma_bits:u32,pub coded_width:u32,pub coded_height:u32,
 pub width:u32,pub height:u32,pub progressive_only:Option<bool>,pub vui:Option<Vui>,pub avc_order:Option<AvcOrder>,
}
fn bound(n:u32,max:u32)->Result<u32>{if n>max{return Err("Parameter outside supported domain".into());}Ok(n)}
fn crop(w:u32,h:u32,sub_x:u32,sub_y:u32,b:&mut Bits<'_>)->Result<(u32,u32)>{
 if b.read(1)?==0{return Ok((w,h));}
 let l=b.ue()?;let r=b.ue()?;let t=b.ue()?;let d=b.ue()?;
 let x=(u64::from(l)+u64::from(r))*u64::from(sub_x);
 let y=(u64::from(t)+u64::from(d))*u64::from(sub_y);
 if x>=u64::from(w)||y>=u64::from(h){return Err("Invalid crop".into());}
 Ok((w-x as u32,h-y as u32))
}
fn scaling_list(b:&mut Bits<'_>,n:usize)->Result<()>{
 let(mut last,mut next)=(8i64,8i64);
 for _ in 0..n{if next!=0{next=(last+i64::from(b.se()?)).rem_euclid(256);}if next!=0{last=next;}}
 Ok(())
}
pub fn avc_sequence(nal:&[u8])->Result<Sequence>{
 if native_nal::nal(Codec::Avc,nal)?.kind!=7{return Err("Expected AVC SPS".into());}
 let x=native_nal::rbsp(&nal[1..])?;let mut b=Bits::new(&x);
 let profile=b.read(8)? as u8;let _constraints=b.read(8)?;let level=b.read(8)? as u8;let id=bound(b.ue()?,31)?;
 let(mut chroma,mut separate,mut luma_bits,mut chroma_bits)=(1, false,8,8);
 if matches!(profile,100|110|122|244|44|83|86|118|128|138|139|134|135){
  chroma=bound(b.ue()?,3)?;if chroma==3{separate=b.read(1)?!=0;}
  luma_bits=8+bound(b.ue()?,6)?;chroma_bits=8+bound(b.ue()?,6)?;b.read(1)?;
  if b.read(1)?!=0{for i in 0..if chroma==3{12}else{8}{if b.read(1)?!=0{scaling_list(&mut b,if i<6{16}else{64})?;}}}
 }else if !matches!(profile,66|77|88){return Err("Unsupported AVC profile prefix".into());}
 let frame_num_bits=4+bound(b.ue()?,12)?;
 let poc_type=bound(b.ue()?,2)?;
 let mut poc_bits=None;let mut delta_always_zero=false;
 match poc_type{0=>{poc_bits=Some(4+bound(b.ue()?,12)?);},1=>{delta_always_zero=b.read(1)?!=0;b.se()?;b.se()?;for _ in 0..bound(b.ue()?,255)?{b.se()?;}},_=>{}}
 let max_refs=bound(b.ue()?,16)?;b.read(1)?;
 let w=(bound(b.ue()?,1023)?+1)*16;let mh=bound(b.ue()?,1023)?+1;
 let frame_only=b.read(1)?!=0;if !frame_only{b.read(1)?;}
 let factor=if frame_only{1}else{2};let h=mh*16*factor;b.read(1)?;
 let cat=if separate{0}else{chroma};
 let (sx,sy)=match cat{1=>(2,2),2=>(2,1),_=>(1,1)};
 let(width,height)=crop(w,h,sx,sy*factor,&mut b)?;
 let vui=if b.read(1)?!=0{Some(avc_vui(&mut b)?)}else{None};
 Ok(Sequence{id,vps:None,profile,level,chroma,luma_bits,chroma_bits,coded_width:w,coded_height:h,width,height,progressive_only:Some(frame_only),vui,avc_order:Some(AvcOrder{frame_num_bits,poc_type,poc_bits,delta_always_zero,max_refs,separate})})
}
fn skip(b:&mut Bits<'_>,mut n:u32)->Result<()>{while n>0{let k=n.min(32);b.read(k as u8)?;n-=k;}Ok(())}
fn ptl(b:&mut Bits<'_>,sub:u32)->Result<(u8,u8)>{
 b.read(2)?;b.read(1)?;let profile=b.read(5)? as u8;skip(b,80)?; // 32 compatibility + 48 constraints
 let level=b.read(8)? as u8;
 let mut flags=Vec::new();for _ in 0..sub{flags.push((b.read(1)?!=0,b.read(1)?!=0));}
 if sub>0{for _ in sub..8{if b.read(2)?!=0{return Err("Reserved sublayer bits".into());}}}
 for (p,l) in flags{if p{skip(b,88)?;}if l{b.read(8)?;}}
 Ok((profile,level))
}
pub fn hevc_sequence(nal:&[u8])->Result<Sequence>{
 if native_nal::nal(Codec::Hevc,nal)?.kind!=33{return Err("Expected HEVC SPS".into());}
 let x=native_nal::rbsp(&nal[2..])?;let mut b=Bits::new(&x);
 let vps=b.read(4)? as u8;let sub=bound(b.read(3)?,6)?;b.read(1)?;
 let(profile,level)=ptl(&mut b,sub)?;let id=bound(b.ue()?,15)?;let chroma=bound(b.ue()?,3)?;
 let separate=chroma==3&&b.read(1)?!=0;
 let w=bound(b.ue()?,16384)?;let h=bound(b.ue()?,16384)?;if w==0||h==0{return Err("Empty picture".into());}
 let(sx,sy)=if separate{(1,1)}else{match chroma{1=>(2,2),2=>(2,1),_=>(1,1)}};
 let(width,height)=crop(w,h,sx,sy,&mut b)?;
 let luma_bits=8+bound(b.ue()?,8)?;let chroma_bits=8+bound(b.ue()?,8)?;
 Ok(Sequence{id,vps:Some(vps),profile,level,chroma,luma_bits,chroma_bits,coded_width:w,coded_height:h,width,height,progressive_only:None,vui:None,avc_order:None})
}
#[derive(Debug,PartialEq,Eq)]pub struct Picture{pub id:u32,pub sps:u32,pub cabac:bool}
pub fn picture(codec:Codec,nal:&[u8])->Result<Picture>{
 let kind=native_nal::nal(codec,nal)?.kind;
 if (codec==Codec::Avc&&kind!=8)||(codec==Codec::Hevc&&kind!=34){return Err("Expected PPS".into());}
 let x=native_nal::rbsp(&nal[if codec==Codec::Avc{1}else{2}..])?;let mut b=Bits::new(&x);
 let(id,sps,cabac)=if codec==Codec::Avc{(bound(b.ue()?,255)?,bound(b.ue()?,31)?,b.read(1)?!=0)}else{(bound(b.ue()?,63)?,bound(b.ue()?,15)?,true)};
 Ok(Picture{id,sps,cabac})
}
pub fn hevc_vps_identity(nal:&[u8])->Result<(u8,u32)>{
 if native_nal::nal(Codec::Hevc,nal)?.kind!=32{return Err("Expected HEVC VPS".into());}
 let x=native_nal::rbsp(&nal[2..])?;let mut b=Bits::new(&x);let id=b.read(4)? as u8;
 b.read(2)?;b.read(6)?;let sub=bound(b.read(3)?,6)?;Ok((id,sub+1))
}
#[test]fn pps_prefix(){assert_eq!(picture(Codec::Avc,&[0x68,0xe0]).unwrap(),Picture{id:0,sps:0,cabac:true});assert!(picture(Codec::Avc,&[0x67,0xe0]).is_err());}

/// Common AAC AudioSpecificConfig prefix, including explicit sample rates.
/// Extension AOT/SBR/PS and program configuration are deliberately rejected.
#[derive(Debug,PartialEq,Eq)]pub struct AacConfig{pub object_type:u32,pub rate:u32,pub channel_config:u32}
pub fn aac_config(data:&[u8])->Result<AacConfig>{
 let mut b=Bits::new(data);let mut a=b.read(5)?;if a==31{a=32+b.read(6)?;}
 let index=b.read(4)?;let rates=[96000,88200,64000,48000,44100,32000,24000,22050,16000,12000,11025,8000,7350];
 let rate=if index==15{b.read(24)?}else{*rates.get(index as usize).ok_or("Reserved AAC rate")?};
 let ch=b.read(4)?;
 if a!=2||rate==0||!(1..=7).contains(&ch){return Err("Unsupported AAC configuration".into());}
 Ok(AacConfig{object_type:a,rate,channel_config:ch})
}
/// Static HDR SEI payloads: preserve exact integer units and declared coordinates.
/// AVC SEI type 6; HEVC prefix/suffix types 39/40.
#[derive(Debug,Default,PartialEq,Eq)]pub struct HdrSei{pub mastering:Option<[u8;24]>,pub light:Option<[u8;4]>}
pub fn hdr_sei(codec:Codec,nal:&[u8])->Result<HdrSei>{
 let k=native_nal::nal(codec,nal)?.kind;
 if !(codec==Codec::Avc&&k==6||codec==Codec::Hevc&&matches!(k,39|40)){return Err("Expected SEI NAL".into());}
 let raw=native_nal::rbsp(&nal[if codec==Codec::Avc{1}else{2}..])?;
 let mut p=0;let mut out=HdrSei::default();
 fn field(x:&[u8],p:&mut usize)->Result<usize>{
  let mut n=0usize;loop{let b=*x.get(*p).ok_or("Truncated SEI")?;*p+=1;n=n.checked_add(usize::from(b)).ok_or("SEI overflow")?;if b!=255{return Ok(n);}}
 }
 while p<raw.len(){
  if raw[p..]==[0x80]{return Ok(out);}
  let ty=field(&raw,&mut p)?;let n=field(&raw,&mut p)?;
  let end=p.checked_add(n).ok_or("SEI overflow")?;let data=raw.get(p..end).ok_or("SEI extent")?;
  match ty{137=>{if out.mastering.is_some(){return Err("Duplicate mastering SEI".into());}out.mastering=Some(data.try_into()?);},144=>{if out.light.is_some(){return Err("Duplicate light SEI".into());}out.light=Some(data.try_into()?);},_=>{}}
  p=end;
 }
 Err("Missing SEI trailing bits".into())
}
#[test]fn aac_and_hdr_prefix(){
 assert_eq!(aac_config(&[0x12,0x10]).unwrap(),AacConfig{object_type:2,rate:44100,channel_config:2});
 assert_eq!(hdr_sei(Codec::Hevc,&[78,1,144,4,1,2,3,4,0x80]).unwrap().light,Some([1,2,3,4]));
}

/// AVC VUI fields preceding HRD. HRD and bitstream restrictions are not yet parsed.
#[derive(Debug,PartialEq,Eq)]pub struct Vui{
 pub aspect_ratio:Option<(u16,u16)>,pub full_range:Option<bool>,
 pub color:Option<(u8,u8,u8)>,pub chroma_location:Option<(u32,u32)>,
 pub timing:Option<(u32,u32,bool)>
}
fn avc_vui(b:&mut Bits<'_>)->Result<Vui>{
 let aspect_ratio=if b.read(1)?!=0{
  let id=b.read(8)?;
  match id{0=>None,255=>{let x=b.read(16)? as u16;let y=b.read(16)? as u16;if x==0||y==0{return Err("Invalid extended SAR".into());}Some((x,y))},
  1..=16=>Some([(1,1),(12,11),(10,11),(16,11),(40,33),(24,11),(20,11),(32,11),(80,33),(18,11),(15,11),(64,33),(160,99),(4,3),(3,2),(2,1)][id as usize-1]),
  _=>return Err("Reserved SAR".into())}
 }else{None};
 if b.read(1)?!=0{b.read(1)?;}
 let(mut full_range,mut color)=(None,None);
 if b.read(1)?!=0{b.read(3)?;full_range=Some(b.read(1)?!=0);if b.read(1)?!=0{color=Some((b.read(8)? as u8,b.read(8)? as u8,b.read(8)? as u8));}}
 let chroma_location=if b.read(1)?!=0{Some((bound(b.ue()?,5)?,bound(b.ue()?,5)?))}else{None};
 let timing=if b.read(1)?!=0{let n=b.read(32)?;let t=b.read(32)?;let fixed=b.read(1)?!=0;if n==0||t==0{return Err("Invalid VUI timing".into());}Some((n,t,fixed))}else{None};
 Ok(Vui{aspect_ratio,full_range,color,chroma_location,timing})
}
#[derive(Debug)]pub struct ParameterBank{pub sequences:Vec<Sequence>,pub pictures:Vec<Picture>,pub vps:Vec<(u8,u32)>}
impl ParameterBank{
 pub fn from_config(codec:Codec,config:&native_nal::Config<'_>)->Result<Self>{
  let mut bank=Self{sequences:Vec::new(),pictures:Vec::new(),vps:Vec::new()};
  for n in &config.sets{
   match (codec,n.kind){
    (Codec::Avc,7)|(Codec::Hevc,33)=>{let s=if codec==Codec::Avc{avc_sequence(n.bytes)?}else{hevc_sequence(n.bytes)?};if bank.sequences.iter().any(|x|x.id==s.id){return Err("Duplicate SPS identity".into());}bank.sequences.push(s);}
    (Codec::Avc,8)|(Codec::Hevc,34)=>{let p=picture(codec,n.bytes)?;if bank.pictures.iter().any(|x|x.id==p.id){return Err("Duplicate PPS identity".into());}bank.pictures.push(p);}
    (Codec::Hevc,32)=>{let v=hevc_vps_identity(n.bytes)?;if bank.vps.iter().any(|x|x.0==v.0){return Err("Duplicate VPS identity".into());}bank.vps.push(v);}
    _=>{}
   }
  }
  if bank.pictures.is_empty()||bank.sequences.is_empty(){return Err("Missing parameter sets".into());}
  for s in &bank.sequences{if let Some(v)=s.vps&& !bank.vps.iter().any(|x|x.0==v){return Err("Unresolved VPS".into());}}
  for p in &bank.pictures{if !bank.sequences.iter().any(|s|s.id==p.sps){return Err("Unresolved SPS".into());}}
  Ok(bank)
 }
 pub fn resolve(&self,id:u32)->Result<(&Picture,&Sequence)>{
  let p=self.pictures.iter().find(|x|x.id==id).ok_or("Unresolved PPS")?;
  Ok((p,self.sequences.iter().find(|s|s.id==p.sps).ok_or("Unresolved SPS")?))
 }
}
#[derive(Debug,PartialEq,Eq)]pub struct SlicePrefix{pub pps:u32,pub first:bool,pub slice_type:Option<u8>}
pub fn slice_prefix(codec:Codec,nal:&[u8])->Result<SlicePrefix>{
 let k=native_nal::nal(codec,nal)?.kind;
 let data=native_nal::rbsp(&nal[if codec==Codec::Avc{1}else{2}..])?;let mut b=Bits::new(&data);
 match codec{
 Codec::Avc if matches!(k,1|5)=>{let first=b.ue()?==0;let ty=bound(b.ue()?,9)? as u8%5;let pps=bound(b.ue()?,255)?;Ok(SlicePrefix{pps,first,slice_type:Some(ty)})}
 Codec::Hevc if k<=31=>{let first=b.read(1)?!=0;if (16..=23).contains(&k){b.read(1)?;}let pps=bound(b.ue()?,63)?;Ok(SlicePrefix{pps,first,slice_type:None})}
 _=>Err("Unsupported slice NAL".into())
 }
}
#[test]fn vui_and_slice_prefix(){
 let mut b=Bits::new(&[0]);assert_eq!(avc_vui(&mut b).unwrap().color,None);
 assert_eq!(slice_prefix(Codec::Avc,&[0x65,0xb8]).unwrap(),SlicePrefix{pps:0,first:true,slice_type:Some(2)});
 assert_eq!(slice_prefix(Codec::Hevc,&[38,1,0xa0]).unwrap().pps,0);
}

/// Extract the DecoderSpecificInfo from a version-zero MP4 ES descriptor.
/// Descriptors are nested, length-coded and bounded, not scanned for magic bytes.
pub fn aac_esds(data:&[u8])->Result<AacConfig>{
 fn desc(x:&[u8])->Result<(u8,&[u8],&[u8])>{
  let tag=*x.first().ok_or("Missing descriptor")?;
  let mut n=0usize;let mut p=1;
  for _ in 0..4{
   let b=*x.get(p).ok_or("Truncated descriptor length")?;p+=1;n=(n<<7)|usize::from(b&127);
   if b&128==0{let end=p.checked_add(n).ok_or("Descriptor overflow")?;return Ok((tag,x.get(p..end).ok_or("Descriptor extent")?,x.get(end..).ok_or("Descriptor extent")?));}
  }Err("Invalid descriptor length".into())
 }
 if data.len()>65536||data.get(..4)!=Some(&[0,0,0,0]){return Err("Invalid esds".into());}
 let(tag,es,tail)=desc(&data[4..])?;if tag!=3||!tail.is_empty()||es.len()<3{return Err("Invalid ES descriptor".into());}
 let flags=es[2];let mut p=3usize;if flags&128!=0{p+=2;}
 if flags&64!=0{p+=1+usize::from(*es.get(p).ok_or("Truncated URL length")?);}
 if flags&32!=0{p+=2;}
 let mut rest=es.get(p..).ok_or("ES optional fields extent")?;let mut found=None;
 while !rest.is_empty(){
  let(tag,dc,next)=desc(rest)?;rest=next;if tag!=4{continue;}
  if dc.len()<13||dc[0]!=0x40||(dc[1]>>2)!=5{return Err("Unsupported AAC decoder descriptor".into());}
  let mut children=&dc[13..];while !children.is_empty(){
   let(tag,asc,next)=desc(children)?;children=next;if tag==5{if found.is_some(){return Err("Duplicate AAC config".into());}found=Some(aac_config(asc)?);}
  }
 }
 found.ok_or_else(||"Missing AAC DecoderSpecificInfo".into())
}
/// Normalize mastering display metadata without floating-point unit ambiguity.
#[derive(Debug,PartialEq,Eq)]pub struct MasteringDisplay{
 pub primaries:[[u16;2];3],pub white:[u16;2],pub max_luminance_1e4:u32,pub min_luminance_1e4:u32
}
pub fn mastering_display(x:&[u8;24])->Result<MasteringDisplay>{
 let c=|i:usize|u16::from_be_bytes([x[i],x[i+1]]);
 let primaries=[[c(0),c(2)],[c(4),c(6)],[c(8),c(10)]];let white=[c(12),c(14)];
 let max=u32::from_be_bytes(x[16..20].try_into()?);let min=u32::from_be_bytes(x[20..24].try_into()?);
 if primaries.iter().chain(std::iter::once(&white)).any(|p|u32::from(p[0])+u32::from(p[1])>50000)||max==0||min>max{return Err("Invalid mastering metadata".into());}
 Ok(MasteringDisplay{primaries,white,max_luminance_1e4:max,min_luminance_1e4:min})
}
#[test]fn esds_nested_config(){
 let mut d=vec![0,0,0,0,3,22,0,1,0,4,17,0x40,0x15];d.extend([0;11]);d.extend([5,2,0x12,0x10]);
 assert_eq!(aac_esds(&d).unwrap(),AacConfig{object_type:2,rate:44100,channel_config:2});
 assert!(aac_esds(&d[..d.len()-1]).is_err());
}

#[derive(Debug,PartialEq,Eq)]pub struct AvcOrder{pub frame_num_bits:u32,pub poc_type:u32,pub poc_bits:Option<u32>,pub delta_always_zero:bool,pub max_refs:u32,pub separate:bool}
#[derive(Debug,PartialEq,Eq)]pub struct AvcPictureTools{
 pub id:u32,pub sps:u32,pub cabac:bool,pub bottom_poc:bool,pub ref_l0:u32,pub ref_l1:u32,
 pub weighted_pred:bool,pub weighted_bipred:u32,pub init_qp_minus26:i32,pub deblocking:bool,pub redundant:bool
}
pub fn avc_picture_tools(nal:&[u8])->Result<AvcPictureTools>{
 if native_nal::nal(Codec::Avc,nal)?.kind!=8{return Err("Expected AVC PPS".into());}
 let x=native_nal::rbsp(&nal[1..])?;let mut b=Bits::new(&x);
 let id=bound(b.ue()?,255)?;let sps=bound(b.ue()?,31)?;let cabac=b.read(1)?!=0;let bottom_poc=b.read(1)?!=0;
 if b.ue()?!=0{return Err("AVC FMO unsupported".into());}
 let ref_l0=1+bound(b.ue()?,31)?;let ref_l1=1+bound(b.ue()?,31)?;
 let weighted_pred=b.read(1)?!=0;let weighted_bipred=bound(b.read(2)?,2)?;
 let init_qp_minus26=b.se()?;if !(-62..=25).contains(&init_qp_minus26){return Err("Invalid PPS QP".into());}
 let _qs=b.se()?;let _chroma=b.se()?;let deblocking=b.read(1)?!=0;let _constrained=b.read(1)?;let redundant=b.read(1)?!=0;
 Ok(AvcPictureTools{id,sps,cabac,bottom_poc,ref_l0,ref_l1,weighted_pred,weighted_bipred,init_qp_minus26,deblocking,redundant})
}
/// AVC slice identity through POC and redundant picture count. The remaining
/// reference marking, weights, QP and deblocking syntax are not consumed.
#[derive(Debug,PartialEq,Eq)]pub struct AvcSliceIdentity{
 pub first_mb:u32,pub slice_type:u8,pub pps:u32,pub frame_num:u32,pub field:bool,pub bottom:bool,
 pub idr_id:Option<u32>,pub poc_lsb:Option<u32>,pub delta_poc:[i32;2],pub header_prefix_bits:usize
}
pub fn avc_slice_identity(nal:&[u8],s:&Sequence,p:&AvcPictureTools)->Result<AvcSliceIdentity>{
 let k=native_nal::nal(Codec::Avc,nal)?.kind;if !matches!(k,1|5)||s.id!=p.sps{return Err("Unresolved AVC slice configuration".into());}
 let o=s.avc_order.as_ref().ok_or("Missing AVC ordering parameters")?;
 let data=native_nal::rbsp(&nal[1..])?;let mut b=Bits::new(&data);
 let first_mb=b.ue()?;let slice_type=bound(b.ue()?,9)? as u8%5;let pps=bound(b.ue()?,255)?;
 if pps!=p.id{return Err("Slice PPS mismatch".into());}
 if o.separate{b.read(2)?;}
 let frame_num=b.read(o.frame_num_bits as u8)?;
 let field=if s.progressive_only==Some(false){b.read(1)?!=0}else{false};
 let bottom=field&&b.read(1)?!=0;
 let idr_id=if k==5{Some(bound(b.ue()?,65535)?)}else{None};
 let mut poc_lsb=None;let mut delta_poc=[0;2];
 if o.poc_type==0{poc_lsb=Some(b.read(o.poc_bits.ok_or("Missing POC width")? as u8)?);if p.bottom_poc&&!field{delta_poc[0]=b.se()?;}}
 if o.poc_type==1&&!o.delta_always_zero{delta_poc[0]=b.se()?;if p.bottom_poc&&!field{delta_poc[1]=b.se()?;}}
 if p.redundant{bound(b.ue()?,127)?;}
 Ok(AvcSliceIdentity{first_mb,slice_type,pps,frame_num,field,bottom,idr_id,poc_lsb,delta_poc,header_prefix_bits:b.position()})
}

/// Progressive AVC I-slice header, including reference marking and deblocking.
/// Non-IDR reference marking (MMCO), SI and field pictures are rejected here.
#[derive(Debug,PartialEq,Eq)]pub struct AvcIntraHeader{pub identity:AvcSliceIdentity,pub qp:i32,pub deblock_idc:Option<u32>,pub data_bit:usize}
pub fn avc_idr_intra_header(nal:&[u8],s:&Sequence,p:&AvcPictureTools)->Result<AvcIntraHeader>{
 let identity=avc_slice_identity(nal,s,p)?;
 if native_nal::nal(Codec::Avc,nal)?.kind!=5||identity.slice_type!=2||identity.field||s.progressive_only!=Some(true)||identity.frame_num!=0{return Err("Unsupported AVC intra header domain".into());}
 if nal[0]&0x60==0{return Err("IDR must be reference picture".into());}
 let data=native_nal::rbsp(&nal[1..])?;let mut b=Bits::new(&data);
 skip(&mut b,u32::try_from(identity.header_prefix_bits)?)?;
 b.read(1)?;b.read(1)?; // no_output_of_prior_pics_flag, long_term_reference_flag
 let qp=26i32.checked_add(p.init_qp_minus26).and_then(|v|v.checked_add(b.se().ok()?)).ok_or("Invalid slice QP")?;
 let min_qp=-6*(s.luma_bits as i32-8);if !(min_qp..=51).contains(&qp){return Err("Slice QP outside depth".into());}
 let deblock_idc=if p.deblocking{let idc=bound(b.ue()?,2)?;if idc!=1{for _ in 0..2{if !(-6..=6).contains(&b.se()?){return Err("Invalid deblocking offset".into());}}}Some(idc)}else{None};
 if p.cabac{while !b.position().is_multiple_of(8){if b.read(1)?!=1{return Err("Invalid CABAC alignment".into());}}}
 Ok(AvcIntraHeader{identity,qp,deblock_idc,data_bit:b.position()})
}
