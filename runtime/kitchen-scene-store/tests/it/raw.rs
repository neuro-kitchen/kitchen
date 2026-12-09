use kitchen_scene_store::source::raw::{Dtype, RawLayout};
use kitchen_scene_store::{DenseSource, MemoryOrder, RawSignal};

/// Stored value of channel `c` at sample `t`.
fn stored(c: usize, t: usize) -> i16 {
    ((t * 7919 + c * 104_729) % 4001) as i16 - 2000
}

fn write(dir: &std::path::Path, name: &str, channels: usize, samples: usize, time_major: bool) -> std::path::PathBuf {
    let mut bytes = vec![0u8; 16]; // a header to skip
    for k in 0..channels * samples {
        let (c, t) = if time_major { (k % channels, k / channels) } else { (k / samples, k % samples) };
        bytes.extend_from_slice(&stored(c, t).to_le_bytes());
    }
    let path = dir.join(format!("{name}.bin"));
    std::fs::write(&path, bytes).unwrap();
    let order = if time_major { "time_major" } else { "channel_major" };
    let meta = format!(
        r#"{{"channels": {channels}, "sample_rate_hz": 1000.0, "format": "int16", "order": "{order}", "gain_uv": 0.5, "offset_uv": 1.0, "header_bytes": 16}}"#
    );
    std::fs::write(dir.join(format!("{name}.meta")), meta).unwrap();
    path
}

#[test]
fn raw_files_read_in_both_orders_with_gain_and_offset() {
    let dir = crate::scratch("raw");
    // Large enough (≥ 2^20 values) for the threaded decoders too
    let (channels, samples) = (37usize, 30_011usize);
    for time_major in [true, false] {
        let rec = RawSignal::open(&write(&dir, &format!("r{time_major}"), channels, samples, time_major)).unwrap();
        let shape = rec.shape();
        assert_eq!((shape.channels, shape.samples, shape.unit.as_deref()), (channels, samples as u64, Some("µV")));
        let picked = [36, 0, 5, 5];
        let range = 1_234u64..29_000;
        let n = (range.end - range.start) as usize;
        let mut out = vec![0.0f32; picked.len() * n];
        rec.read(&picked, range.clone(), &mut out).unwrap();
        for (i, &c) in picked.iter().enumerate() {
            for s in [0, 1, n / 2, n - 1] {
                let want = stored(c, range.start as usize + s) as f32 * 0.5 + 1.0;
                assert_eq!(out[i * n + s], want, "time_major {time_major}, channel {c}, sample {s}");
            }
        }
        let mut native = vec![0.0f32; channels * n];
        let order = rec.read_native(range.clone(), &mut native).unwrap();
        assert_eq!(order, if time_major { MemoryOrder::TimeMajor } else { MemoryOrder::ChannelMajor });
        let at = |c: usize, s: usize| if time_major { native[s * channels + c] } else { native[c * n + s] };
        assert_eq!(at(3, 17), stored(3, range.start as usize + 17) as f32 * 0.5 + 1.0);
        assert!(rec.read(&[channels], 0..1, &mut [0.0]).is_err(), "a channel past the last");
        assert!(rec.read(&[0], 0..samples as u64 + 1, &mut vec![0.0; samples + 1]).is_err());
    }
}

#[test]
fn sidecars_say_what_they_hold() {
    let l = RawLayout::from_sidecar(
        r#"{"channels": 2, "sample_rate_hz": 20000, "dtype": "<f4", "gain": 1e-6, "unit": "V"}"#,
    )
    .unwrap();
    assert_eq!((l.dtype, l.order, l.unit.as_deref()), (Dtype::F32, MemoryOrder::TimeMajor, Some("V")));
    assert!(RawLayout::from_sidecar("imSampRate=30000\nnSavedChans=385").is_err(), "SpikeGLX text is the app's");
    assert!(RawLayout::from_sidecar(r#"{"channels": 2}"#).is_err());
}
