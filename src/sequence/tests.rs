use super::*;

fn sample() -> Raster {
    Raster {
        w: 17,
        h: 19,
        rgba: [35, 81, 95, 255].repeat(17 * 19),
    }
}

#[test]
fn one_frame_loop_and_damage() -> Result<()> {
    let c = Cancel::new(false);
    let mut source = Sequence::new(17, 19, 3)?;
    source.push(&sample(), 50 * MS)?;
    for kind in ["apng", "webp", "gif"] {
        let mut file = tempfile::tempfile()?;
        source.encode(&mut file, kind, 80, true, 80, &c)?;
        assert_eq!(detect(&mut file)?, Some(kind));
        let seq = decode(&mut file, &c)?;
        assert_eq!(seq.duration(), 50 * MS);
        assert_eq!(seq.loops, 3);
        assert_eq!(seq.frames.len(), 1);
        assert_eq!(seq.frame(0)?.rgba, sample().rgba);
        file.set_len(file.metadata()?.len() - 1)?;
        assert!(decode(&mut file, &c).is_err(), "{kind}");
    }
    Ok(())
}

#[test]
fn unchanged_and_local_frames_preserve_hidden_rgb_and_timing() -> Result<()> {
    let c = Cancel::new(false);
    let mut s = Sequence::new(17, 19, 0)?;
    let mut im = sample();
    im.rgba[3] = 0;
    for i in [1, 1, 2] {
        im.rgba[(17 * 7 + 3) * 4..(17 * 7 + 4) * 4].copy_from_slice(&[i, 51, 27, 0]);
        s.push(&im, SECOND / 24)?;
    }
    for (kind, exact) in [
        ("webp", true),
        ("webp", false),
        ("gif", false),
        ("apng", true),
    ] {
        let mut file = tempfile::tempfile()?;
        s.encode(&mut file, kind, 80, exact, 80, &c)?;
        let seq = decode(&mut file, &c)?;
        let expected = match kind {
            "gif" => 120 * MS,
            "webp" => 125 * MS,
            _ => 3 * (SECOND / 24),
        };
        assert_eq!(seq.duration(), expected);
        assert_eq!(seq.loops, 0);
        if exact {
            assert_eq!(seq.frames[1].w, 1);
            assert_eq!(seq.frames[2].x, if kind == "webp" { 2 } else { 3 });
            for i in 0..3 {
                assert_eq!(seq.frame(i)?.rgba, s.frame(i)?.rgba)
            }
        }
    }
    Ok(())
}

#[test]
fn apng_poster_is_not_a_frame() -> Result<()> {
    let c = Cancel::new(false);
    let mut s = Sequence::new(17, 19, 1)?;
    s.set_poster(&sample())?;
    let mut im = sample();
    im.rgba.fill(0);
    s.push(&im, SECOND / 24)?;
    let mut file = tempfile::tempfile()?;
    s.encode(&mut file, "apng", 80, true, 80, &c)?;
    let seq = decode(&mut file, &c)?;
    assert_eq!(seq.frames.len(), 1);
    assert_eq!(seq.poster()?.unwrap().rgba, sample().rgba);
    assert_eq!(seq.frame(0)?.rgba, im.rgba);
    assert_eq!(seq.frames[0].fraction, Some((1, 24)));
    Ok(())
}

#[test]
fn compose_restore_clear_and_over() -> Result<()> {
    let c = Cancel::new(false);
    let mut s = Sequence::new(2, 1, 0)?;
    let mut canvas = Canvas::new(&s, [0; 4]);
    let mut f = Frame::full(1, 1, MS);
    canvas.render(&mut s, f.clone(), &[255, 0, 0, 255], &c)?;
    f.blend = "over";
    f.disposal = "previous";
    canvas.render(&mut s, f.clone(), &[0, 255, 0, 128], &c)?;
    f.disposal = "background";
    canvas.render(&mut s, f.clone(), &[0; 4], &c)?;
    f.x = 1;
    canvas.render(&mut s, f, &[255; 4], &c)?;
    assert_eq!(s.frame(1)?.rgba[..4], [127, 128, 0, 255]);
    assert_eq!(s.frame(2)?.rgba[..4], [255, 0, 0, 255]);
    assert_eq!(s.frame(3)?.rgba, [0, 0, 0, 0, 255, 255, 255, 255]);
    Ok(())
}

#[test]
fn refuse_over_budget_and_unrepresentable_delays() -> Result<()> {
    for (w, h, count) in [
        (3840, 2160, 100),
        (1280, 720, 1000),
        (8192, 8192, 1),
        (1, 1, 10001),
    ] {
        assert!(admit(w, h, count).is_err());
    }
    admit(640, 360, 1000)?;
    let mut s = Sequence::new(17, 19, 1)?;
    s.push(&sample(), MS)?;
    assert!(s.push(&sample(), HOUR).is_err());
    assert!(s.timeline("gif").is_err());
    s.frames[0].delay = 1;
    assert!(s.timeline("webp").is_err());
    assert!(s.timeline("apng").is_err());
    s.frames[0].delay = SECOND / 65535;
    assert_eq!(s.timeline("apng")?, [SECOND / 65535]);
    s.frames[0].delay = 0;
    assert_eq!(s.timeline("apng")?, [0]);
    assert!(
        s.encode(
            &mut tempfile::tempfile()?,
            "apng",
            80,
            true,
            80,
            &Cancel::new(true)
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn gif_complete_lzw_and_transparent_background() -> Result<()> {
    let c = Cancel::new(false);
    let mut file = tempfile::tempfile()?;
    // An eight-bit palette and these seven samples align the LZW end
    // marker at a boundary where gif 0.14.2's optional strict check fails.
    let palette = vec![82; 768];
    let mut encoder = gif::Encoder::new(&mut file, 7, 1, &palette).unwrap();
    let frame = gif::Frame {
        width: 7,
        height: 1,
        transparent: Some(16),
        buffer: vec![0, 16, 96, 184, 94, 111, 36].into(),
        ..Default::default()
    };
    encoder.write_frame(&frame).unwrap();
    encoder.into_inner().unwrap();
    let seq = decode(&mut file, &c)?;
    assert_eq!(seq.loops, 1);
    assert_eq!(seq.frame(0)?.rgba[..8], [82, 82, 82, 255, 0, 0, 0, 0]);
    Ok(())
}

#[test]
fn transformed_apng_keeps_rational_delay() -> Result<()> {
    let c = Cancel::new(false);
    let mut file = tempfile::tempfile()?;
    let mut encoder = png::Encoder::new(&mut file, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(1, 3).unwrap();
    encoder.set_frame_delay(1001, 30000).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[35, 81, 95, 255]).unwrap();
    writer.finish().unwrap();
    let src = decode(&mut file, &c)?;
    let mut dst = Sequence::new(17, 19, src.loops)?;
    dst.push_transformed(&sample(), &src.frames[0])?;
    dst.encode(&mut file, "apng", 80, true, 80, &c)?;
    let out = decode(&mut file, &c)?;
    assert_eq!(out.frames[0].fraction, Some((1001, 30000)));
    assert_eq!(out.frames[0].delay, src.frames[0].delay);
    assert_eq!((out.frames[0].w, out.frames[0].h), (17, 19));
    Ok(())
}

#[test]
fn spool_keeps_offsets_across_rollover() -> Result<()> {
    let mut s = Sequence::new(128, 128, 1)?;
    let mut im = Raster {
        w: 128,
        h: 128,
        rgba: vec![0; 128 * 128 * 4],
    };
    s.set_poster(&im)?;
    for i in 1..=3 {
        im.rgba.fill(i);
        s.push(&im, MS)?;
    }
    assert!(!s.storage.get_mut().is_rolled());
    // Read an earlier frame so the next append must first seek to the end.
    assert_eq!(s.frame(0)?.rgba[0], 1);
    im.rgba.fill(4);
    s.push(&im, MS)?;
    assert!(s.storage.get_mut().is_rolled());
    assert!(s.poster()?.unwrap().rgba.iter().all(|&b| b == 0));
    s.frames.reverse();
    for i in 0..4 {
        assert!(s.frame(i)?.rgba.iter().all(|&b| b == 4 - i as u8));
    }
    Ok(())
}
