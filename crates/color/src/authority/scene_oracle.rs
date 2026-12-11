//! Independent scalar FP64 reference: no calls into production math for expectations.
use super::*;
fn close(a:f32,b:f64){assert!((a as f64-b).abs()<=2e-5*b.abs().max(1.),"{a} != {b}");}
fn reference_grade(x:[f32;3],g:&SceneGrade)->[f64;3]{
    let e=2f64.powf(g.exposure_ev as f64);
    let mut a=[0.;3];
    for i in 0..3{a[i]=(x[i] as f64*e*g.gain[i] as f64+g.offset[i] as f64)*g.contrast as f64+(1.-g.contrast as f64)*g.pivot as f64;}
    let y=0.21263900587151036*a[0]+0.7151686787677559*a[1]+0.07219231536073371*a[2];
    a.map(|v|v*g.saturation as f64+y*(1.-g.saturation as f64))
}
fn signal(intent:Intent,range:Range)->Signal{Signal{matrix:Matrix::Rgb,range,layout:Layout::Rgb,bits:10,alpha:Alpha::Straight,intent,chroma:None,peak_nits:None,route:Route::NativeHighDepth}}
#[test]fn extended_grade_oracle(){
    let g=SceneGrade{exposure_ev:1.25,gain:[0.9,1.1,1.3],offset:[-0.02,0.03,0.],contrast:1.2,saturation:0.7,..Default::default()};
    let prepared=g.prepare(Gamut::Bt709).unwrap();
    for i in -1000..=1000{let x=[i as f32/100.,0.18,-0.4];let p=ScenePixel::new(x,0.4,Gamut::Bt709).unwrap();let v=prepared.apply(p).unwrap();assert_eq!(v.alpha(),0.4);for (a,b) in v.rgb().into_iter().zip(reference_grade(x,&g)){close(a,b);}}
}
#[test]fn negative_and_highlight_survive_and_recover(){
    let p=ScenePixel::new([-0.5,0.18,8.],0.5,Gamut::Bt709).unwrap();
    let up=SceneGrade{exposure_ev:3.,..Default::default()}.prepare(Gamut::Bt709).unwrap().apply(p).unwrap();
    assert_eq!(up.rgb()[0],-4.);assert_eq!(up.rgb()[2],64.);
    let down=SceneGrade{exposure_ev:-3.,..Default::default()}.prepare(Gamut::Bt709).unwrap().apply(up).unwrap();
    for(a,b)in down.rgb().into_iter().zip(p.rgb()){close(a,b as f64);}
    assert!(srgb_delivery(p,DeliveryPolicy::Reject).is_err());
    assert_eq!(p.premultiplied().rgb,[-0.25,0.09,4.]);
}
#[test]fn curves_and_signed_coordinates(){
    let c=ExtendedCurve{points:vec![[0.,0.],[0.5,0.25],[1.,1.]],extrapolation:Extrapolation::Linear};
    for i in -200..=300{let x=i as f32/100.;let y=if x<=0.5{0.5*x as f64}else{1.5*x as f64-0.5};close(c.sample(x).unwrap(),y);}
    for x in [-8.,-1.,-0.003,0.,0.18,1.,4.,32.]{let q=GradeCoordinates::SignedSrgb.encode([x;3])[0];let abs=(x as f64).abs();let refq=if abs<=0.0031308{12.92*abs}else{1.055*abs.powf(1./2.4)-0.055};close(q,refq*(x as f64).signum());close(GradeCoordinates::SignedSrgb.decode([q;3])[0],x as f64);}
    assert!(ExtendedCurve{extrapolation:Extrapolation::Reject,..c.clone()}.sample(-1.).is_err());
    assert_eq!(ExtendedCurve{extrapolation:Extrapolation::Hold,..c}.sample(2.).unwrap(),1.);
}
#[test]fn camera_log_and_limited_range(){
    let s=signal(Intent::Managed(ColorSpace::SLog3SGamut3),Range::Full).prepare_scene(Gamut::SGamut3).unwrap();
    for v in [-0.2f32,0.,0.4,0.9,1.2]{let code=v as f64*1023.;let expected=if code>=171.2102946929{10f64.powf((code-420.)/261.5)*0.19-0.01}else{(code-95.)*0.01125/(171.2102946929-95.)};close(s.rgb([v;3],1.).unwrap().rgb()[0],expected);}
    let limited=signal(Intent::Managed(ColorSpace::SLog3SGamut3),Range::Limited).prepare_scene(Gamut::SGamut3).unwrap();
    close(limited.rgb([420./1023.;3],1.).unwrap().rgb()[0],0.18);
    let s=signal(Intent::Linear709,Range::Limited).prepare_scene(Gamut::Bt709).unwrap();
    let p=s.rgb([0.,1.,0.5],1.).unwrap();assert!(p.rgb()[0]<0.&&p.rgb()[1]>1.);
}
#[test]fn gamut_matrix_and_domain_gate(){
    let s=signal(Intent::Linear709,Range::Full).prepare_scene(Gamut::Bt2020).unwrap();
    // Rec.709 to Rec.2020 D65 matrix, independently tabulated coefficients.
    let x=s.rgb([1.,0.,0.],1.).unwrap();
    for (a,b) in x.rgb().into_iter().zip([0.6274039,0.0690973,0.0163914]){close(a,b);}
    assert!(signal(Intent::Managed(ColorSpace::Rec2100Pq),Range::Full).prepare_scene(Gamut::Bt2020).is_err());
    assert!(signal(Intent::Srgb,Range::Full).prepare_scene(Gamut::Bt2020).is_err());
    assert!(ScenePixel::new([f32::NAN,0.,0.],1.,Gamut::Bt709).is_err());
}
