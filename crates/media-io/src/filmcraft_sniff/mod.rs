//! Bounded signature detection only; never a decoder or validation result.
mod detect;
mod kind;
pub use detect::{identify,HEAD};
pub use kind::{Kind,Family};
use std::{fs::File,io::{self,Read},path::Path};
/// At most HEAD bytes, even for large files. Does not trust file extensions.
pub fn inspect(path:&Path)->io::Result<Option<Kind>>{
 let mut data=Vec::with_capacity(HEAD);
 File::open(path)?.take(HEAD as u64).read_to_end(&mut data)?;
 Ok(identify(&data))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn signatures(){assert_eq!(identify(b"\0\0\0\x18ftypisom\0\0\0\0isommp42"),Some(Kind::Mp4));assert_eq!(identify(b"\0\0\0\x14ftypqt  \0\0\0\0qt  "),Some(Kind::QuickTime));assert_eq!(identify(b"RIFF\0\0\0\0WAVE"),Some(Kind::Wav));assert_eq!(identify(b"RIFF\0\0\0\0AVI "),Some(Kind::Avi));assert_eq!(identify(b"\x1a\x45\xdf\xa3\x42\x82\x84webm"),Some(Kind::WebM));assert_eq!(identify(b"fLaC"),Some(Kind::Flac));}
 #[test]fn truncation_and_garbage(){let b=b"\0\0\0\x18ftypisom\0\0\0\0isommp42";for n in 0..b.len(){let _=identify(&b[..n]);}assert_eq!(identify(b""),None);assert_eq!(identify(b"not a media file"),None);}
}
