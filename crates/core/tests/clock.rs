use douno_core::{time::*, Clip, OutputProfile, SR};
fn profile(fps: Rate) -> OutputProfile {
    OutputProfile {
        width: 1920,
        height: 1080,
        fps,
    }
}
fn clip() -> Clip {
    Clip {
        id: 1,
        asset_id: "a".into(),
        start_frame: 1,
        frames: 1,
        source_start: 99,
        locked: true,
    }
}
#[test]
fn absolute_cut_is_not_a_local_duration() {
    let p = profile(Rate::FPS_29_97);
    let v = clip().timing(&p).unwrap();
    assert_eq!(
        (v.audio.start.ticks, v.audio.end_exclusive.ticks),
        (1601, 3203)
    );
    assert_eq!(
        (v.source.start.ticks, v.source.end_exclusive.ticks),
        (99, 1701)
    );
    assert_eq!(p.samples_at(1), 1601);
    assert_eq!(p.checked_frame_at(1601, Rounding::Floor), Ok(0));
    assert_eq!(p.checked_frame_at(1601, Rounding::Nearest), Ok(1));
}
#[test]
fn boundaries_reject_overflow() {
    let p = profile(Rate::FPS_30);
    for c in [
        Clip {
            frames: u64::MAX,
            ..clip()
        },
        Clip {
            start_frame: i64::MAX as u64,
            ..clip()
        },
        Clip {
            source_start: i64::MAX as u64,
            ..clip()
        },
    ] {
        assert_eq!(c.timing(&p), Err(TimeError::Overflow));
    }
    assert_eq!(
        p.checked_frame_at(u64::MAX, Rounding::Floor),
        Err(TimeError::Overflow)
    );
}
#[test]
fn compatible_matches_legacy() {
    assert_eq!(SR, Rate::AUDIO_48K.num as u64);
    for rate in [Rate::FPS_24, Rate::FPS_30, Rate::FPS_60] {
        let p = profile(rate);
        p.validate_compatible().unwrap();
        for f in 0..=1800 * rate.num as u64 {
            let s = p.samples_at(f);
            assert_eq!(p.checked_samples_at(f), Ok(s as i64));
            assert_eq!(
                p.checked_frame_at(s, Rounding::Nearest),
                Ok(p.frame_at(s) as i64)
            );
        }
    }
}
#[test]
fn rational_profiles_are_separate() {
    for fps in [
        Rate::FPS_23_976,
        Rate::FPS_29_97,
        Rate::FPS_59_94,
        Rate {
            num: 60000,
            den: 2002,
        },
    ] {
        let p = profile(fps);
        p.validate().unwrap();
        assert!(p.validate_compatible().is_err());
    }
    for fps in [
        Rate { num: 0, den: 0 },
        Rate { num: 30, den: 0 },
        Rate::AUDIO_48K,
    ] {
        assert!(profile(fps).validate().is_err());
    }
}
#[test]
fn validated_json() {
    let r = clip().timing(&profile(Rate::FPS_23_976)).unwrap().timeline;
    let mut v = serde_json::to_value(r).unwrap();
    assert_eq!(serde_json::from_value::<TimeRange>(v.clone()).unwrap(), r);
    v["end_exclusive"]["ticks"] = 0.into();
    assert!(serde_json::from_value::<TimeRange>(v.clone()).is_err());
    v["start"]["rate_den"] = 0.into();
    assert!(serde_json::from_value::<RationalTime>(v["start"].clone()).is_err());
}
