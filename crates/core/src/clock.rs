//! Read-only views over schema 1. Source offsets are samples, never frames.
use crate::time::{Rate, RationalTime, Rounding, TimeError, TimeRange};
use crate::{Clip, OutputProfile, Project, Track, SR};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipTiming {
    pub timeline: TimeRange,
    pub audio: TimeRange,
    pub source: TimeRange,
}
fn ticks(v: u64) -> Result<i64, TimeError> {
    v.try_into().map_err(|_| TimeError::Overflow)
}
impl OutputProfile {
    pub fn checked_samples_at(&self, frame: u64) -> Result<i64, TimeError> {
        Ok(RationalTime::new(ticks(frame)?, self.fps)?
            .convert(Rate::AUDIO_48K, Rounding::Floor)?
            .ticks)
    }
    pub fn checked_frame_at(&self, sample: u64, rounding: Rounding) -> Result<i64, TimeError> {
        Ok(RationalTime::new(ticks(sample)?, Rate::AUDIO_48K)?
            .convert(self.fps, rounding)?
            .ticks)
    }
}
impl Clip {
    pub fn timing(&self, profile: &OutputProfile) -> Result<ClipTiming, TimeError> {
        let start = ticks(self.start_frame)?;
        let end = start
            .checked_add(ticks(self.frames)?)
            .ok_or(TimeError::Overflow)?;
        let timeline = TimeRange::new_timeline(
            RationalTime::new(start, profile.fps)?,
            RationalTime::new(end, profile.fps)?,
        )?;
        let (a, b) = timeline.sample_span(SR as u32)?;
        let origin = ticks(self.source_start)?;
        let span = |x, y| {
            TimeRange::new_timeline(
                RationalTime::new(x, Rate::AUDIO_48K)?,
                RationalTime::new(y, Rate::AUDIO_48K)?,
            )
        };
        Ok(ClipTiming {
            timeline,
            audio: span(a, b)?,
            source: span(
                origin,
                origin.checked_add(b - a).ok_or(TimeError::Overflow)?,
            )?,
        })
    }
}
impl Track {
    pub fn timings<'a>(
        &'a self,
        p: &'a OutputProfile,
    ) -> impl Iterator<Item = Result<(u64, ClipTiming), TimeError>> + 'a {
        self.clips.iter().map(move |c| Ok((c.id, c.timing(p)?)))
    }
}
impl Project {
    pub fn clip_timings(
        &self,
    ) -> impl Iterator<Item = Result<(u64, u64, ClipTiming), TimeError>> + '_ {
        self.tracks.iter().flat_map(move |t| {
            t.timings(&self.profile)
                .map(move |r| r.map(|(id, v)| (t.id, id, v)))
        })
    }
}
