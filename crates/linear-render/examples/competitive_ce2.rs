fn main()->Result<(),Box<dyn std::error::Error>>{
 let args=std::env::args().skip(1).collect::<Vec<_>>();if args.len()<2||args.len()>3||args.get(2).is_some_and(|s|s!="--gpu"){return Err("Usage: competitive_ce2 OUT_DIR COMMIT_SHA [--gpu]".into())}
 let report=douno_linear_render::competitive_color::run(std::path::Path::new(&args[0]),&args[1],args.len()==3)?;
 println!("{}",serde_json::to_string_pretty(&report)?);if report["passed"]!=true{return Err("Competitive digital gate failed; evidence retained".into())}Ok(())
}
