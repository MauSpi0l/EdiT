use super::*;
fn pixel(x:[f32;3])->ScenePixel{ScenePixel::new(x,0.7,Gamut::Bt709).unwrap()}
fn apply(p:Primary,x:[f32;3])->[f32;3]{PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:vec![p]}]}.prepare(Gamut::Bt709).unwrap().apply(pixel(x)).unwrap().rgb()}
fn close(a:f32,b:f64){assert!((a as f64-b).abs()<3e-5*b.abs().max(1.),"{a} != {b}")}
#[test]fn neutral_bit_exact(){
    let ops=vec![Primary::Lggo{lift:[0.;3],gamma:[1.;3],gain:[1.;3],offset:[0.;3],coordinates:GradeCoordinates::SignedSrgb},Primary::WhiteBalance{source:WhitePoint::D65,target:WhitePoint::D65,method:Adaptation::Cat16},Primary::Contrast{pivot:0.18,slope:1.,toe:0.,shoulder:0.,axis:Axis::Luminance},Primary::Exposure{ev:0.},Primary::Wheel{ev:0.,tint:[0.;3]},Primary::PerceptualSaturation{factor:1.},Primary::ColorBoost{amount:0.,threshold:0.2},Primary::SoftClip{low:0.,high:1.,knee:0.,axis:Axis::Channels}];
    for x in [[-5.,0.18,32.],[0.;3],[0.5;3]]{let p=pixel(x);let s=PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:ops.clone()}]}.prepare(Gamut::Bt709).unwrap();assert_eq!(s.apply(p).unwrap(),p);}
}
#[test]fn lggo_oracle_and_direction(){
    let op=Primary::Lggo{lift:[0.;3],gamma:[2.;3],gain:[1.5;3],offset:[0.1;3],coordinates:GradeCoordinates::Linear};
    for i in -1000..=1000{let x=i as f32/100.;let y=apply(op.clone(),[x;3])[0];close(y,(x as f64).signum()*(x as f64).abs().sqrt()*1.5+0.1);}
}
#[test]fn contrast_soft_clip_continuity(){
    let c=Primary::Contrast{pivot:0.18,slope:1.3,toe:0.2,shoulder:0.4,axis:Axis::Channels};
    let s=Primary::SoftClip{low:-0.1,high:1.,knee:0.4,axis:Axis::Channels};
    let mut last=[f32::NEG_INFINITY;2];
    for i in -1000..=1000{let x=i as f32/100.;let a=apply(c.clone(),[x;3])[0];let b=apply(s.clone(),[x;3])[0];assert!(a>last[0]&&b>last[1]);last=[a,b];let d=(x as f64-0.18f32 as f64)*1.3f32 as f64;close(a,0.18f32 as f64+d/(1.+d.abs()*if d<0.{0.2f32 as f64}else{0.4f32 as f64}));}
    for p in [-0.1,1.]{let lo=apply(s.clone(),[p-0.0001;3])[0];let hi=apply(s.clone(),[p+0.0001;3])[0];assert!((hi-lo-0.0002).abs()<1e-6)}
    assert!(apply(s.clone(),[10.;3])[0]>1.);assert!(apply(s,[-10.;3])[0]<0.);
}
#[test]fn cat_white_mapping_and_inverse(){
    let source=WhitePoint::Xy{x:0.34567,y:0.35850};let target=WhitePoint::D65;
    for method in [Adaptation::Bradford,Adaptation::Cat16]{
        for g in [Gamut::Bt709,Gamut::Bt2020,Gamut::Awg4]{
            let gmat=g.to_xyz();let src=mul_vec(&inverse(&gmat),xyz(source.xy().unwrap()));
            let m=adaptation_matrix(g,source,target,method).unwrap();let out=mul_vec(&m,src);
            for v in out{assert!((v-1.).abs()<1e-9)}
            let rev=adaptation_matrix(g,target,source,method).unwrap();let x=[-0.2,0.4,5.];let y=mul_vec(&rev,mul_vec(&m,x));for (a,b) in y.into_iter().zip(x){assert!((a-b).abs()<1e-9)}
        }
    }
    let p=WhitePoint::Temperature{kelvin:6500.,tint_duv:0.}.xy().unwrap();assert!((p[0]-0.3135).abs()<0.002);
    let a=WhitePoint::Temperature{kelvin:6500.,tint_duv:0.01}.xy().unwrap();let a=uv(a);let p=uv(p);assert!(((a[0]-p[0]).hypot(a[1]-p[1])-0.01).abs()<1e-9);assert!(a[1]>p[1]);
}
#[test]fn selective_controls_and_macro(){
    let inf=Influence::Window{low:-1.,high:1.,feather:1.};assert_eq!(inf.weight(-2.),0.);assert_eq!(inf.weight(-1.5),0.5);assert_eq!(inf.weight(0.),1.);assert_eq!(inf.weight(2.),0.);assert_eq!(inf.weight(f32::NEG_INFINITY),0.);
    let s=PrimaryStack{controls:vec![Control{influence:inf,strength:0.5,operations:vec![Primary::Exposure{ev:1.},Primary::Exposure{ev:1.}]}]}.prepare(Gamut::Bt709).unwrap();
    close(s.apply(pixel([0.18;3])).unwrap().rgb()[0],0.45);assert_eq!(s.apply(pixel([32.;3])).unwrap().rgb(),[32.;3]);
    assert_eq!(Influence::Shadows{end:0.,feather:1.}.weight(f32::NEG_INFINITY),1.);
}
#[test]fn perceptual_chroma_and_boost(){
    for x in [[0.4,0.3,0.2],[-0.1,0.4,2.],[2.,3.,1.]]{
        let y=apply(Primary::PerceptualSaturation{factor:1.5},x);let a=lab(x);let b=lab(y);close(b[0],a[0] as f64);close(b[1],1.5*a[1] as f64);close(b[2],1.5*a[2] as f64);
    }
    let low=[0.4,0.39,0.38];let high=[1.,0.,0.];let ratio=|x:[f32;3]|{let a=lab(x);let b=lab(apply(Primary::ColorBoost{amount:1.,threshold:0.3},x));b[1].hypot(b[2])/a[1].hypot(a[2])};assert!(ratio(low)>ratio(high));
    assert_eq!(apply(Primary::PerceptualSaturation{factor:3.},[0.3;3]),[0.3;3]);
}
#[test]fn spatial_detail_and_invalid(){
    let d=TonalDetail{amount:0.5,influence:Influence::All,scale:0.18};let flat=vec![pixel([0.3;3]);9];let out=d.frame(&flat,3,3,1).unwrap();for p in out{close(p.rgb()[0],0.3)}
    let mut x=vec![pixel([0.1;3]);9];x[4]=pixel([0.4;3]);let out=d.frame(&x,3,3,1).unwrap();assert!(out[4].rgb()[0]>0.4&&out[0].rgb()[0]<0.1);assert_eq!(out[4].alpha(),0.7);
    assert!(d.frame(&x,3,2,1).is_err());
    assert!(PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:vec![Primary::Exposure{ev:f32::NAN}]}]}.prepare(Gamut::Bt709).is_err());
}

#[test]fn partial_neutral_and_luminance_axis(){
 let x=[-0.2,0.17,3.];let p=pixel(x);let s=PrimaryStack{controls:vec![Control{influence:Influence::All,strength:0.37,operations:vec![Primary::Exposure{ev:0.}]}]}.prepare(Gamut::Bt709).unwrap();assert_eq!(s.apply(p).unwrap(),p);
 let y=apply(Primary::Contrast{pivot:0.18,slope:1.2,toe:0.1,shoulder:0.1,axis:Axis::Luminance},x);for i in 1..3{close(y[i]-y[0],(x[i]-x[0]) as f64)}
}
