//! In-memory domain benchmark. Set ITB_KERNEL_CSV to a new file and run
//! cargo test --release --locked --test kernel -- --ignored
//! ITB_KERNEL_FULL=1 selects 3 rounds of 30 samples instead of one round of 3.
//! Timings include domain validation, allocation and worker startup, but
//! exclude input preparation, the CLI, file IO, output hashing and CSV writes.

use itb::{Cancel, Raster, barcode, geometry};
use sha2::{Digest, Sha256};
use std::{env, fmt::Write as _, fs::File, hint::black_box, io::Write as _, time::Instant};

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
#[ignore = "explicit kernel benchmark only"]
fn kernel() -> Result<(), Box<dyn std::error::Error>> {
    let dest = env::var_os("ITB_KERNEL_CSV").ok_or("set ITB_KERNEL_CSV to a new output file")?;
    let (rounds, samples) = match env::var("ITB_KERNEL_FULL").as_deref() {
        Ok("1") => (3, 30),
        Ok("0") | Err(env::VarError::NotPresent) => (1, 3),
        _ => return Err("ITB_KERNEL_FULL must be 0 or 1".into()),
    };
    let mut csv = String::from(
        "operation,round,sample,batch,elapsed_ns,input_sha256,output_width,output_height,output_rgba_sha256\n",
    );
    let cancel = Cancel::new(false);
    let (w, h) = (1024, 768);
    let pixels = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            [x as u8, y as u8, (x ^ y) as u8, (x + 3 * y) as u8]
        })
        .collect::<Vec<_>>();
    let input_hash = digest(&pixels);
    let crop = geometry::Crop {
        width: Some("50%".into()),
        height: Some("50%".into()),
        anchor: "center".into(),
    };
    for round in 1..=rounds {
        // The first call to each kernel in each round is a warm-up.
        for op in [
            "crop_center",
            "resize_linear",
            "resize_lanczos",
            "rotate_90",
            "rotate_31",
        ] {
            let mut reference = None;
            for i in 0..=samples {
                let input = Raster {
                    w,
                    h,
                    rgba: pixels.clone(),
                };
                let start = Instant::now();
                let out = black_box(
                    match op {
                        "crop_center" => geometry::crop(input, &crop, &cancel),
                        "resize_linear" => {
                            geometry::resize_exact(input, w / 2, h / 2, "linear", &cancel)
                        }
                        "resize_lanczos" => {
                            geometry::resize_exact(input, w / 2, h / 2, "lanczos", &cancel)
                        }
                        "rotate_90" => geometry::rotate(input, 90., &cancel),
                        "rotate_31" => geometry::rotate(input, 31., &cancel),
                        _ => unreachable!(),
                    }
                    .unwrap(),
                );
                let ns = start.elapsed().as_nanos();
                let size = match op {
                    "rotate_90" => (h, w),
                    "rotate_31" => geometry::rotate_size(w, h, 31.).unwrap(),
                    _ => (w / 2, h / 2),
                };
                assert_eq!((out.w, out.h), size);
                assert_eq!(out.rgba.len(), 4 * out.w * out.h);
                let hash = digest(&out.rgba);
                if i == 0 {
                    reference = Some(hash);
                } else {
                    assert_eq!(reference.as_ref(), Some(&hash), "{op} output changed");
                    writeln!(
                        csv,
                        "{op},{round},{i},1,{ns},{input_hash},{},{},{hash}",
                        out.w, out.h
                    )?;
                }
            }
        }
        // Includes symbol matrix generation. No rendering or PNG encoding.
        for (kind, batch) in [("qr", 16), ("code128", 64)] {
            let data = "ITB-P6-1234567890";
            let hash = digest(data.as_bytes());
            let plan = || {
                barcode::plan(barcode::Options {
                    symbology: kind,
                    data: black_box(data),
                    error_correction: "M",
                    module_size: 10,
                    border: 4,
                    module_width: 2,
                    module_height: 80,
                    draw_text: true,
                })
                .unwrap()
            };
            let (width, height) = plan().size();
            for i in 1..=samples {
                let start = Instant::now();
                for _ in 0..batch {
                    assert_eq!(black_box(plan()).size(), (width, height));
                }
                let ns = start.elapsed().as_nanos();
                writeln!(
                    csv,
                    "plan_{kind},{round},{i},{batch},{ns},{hash},{width},{height},"
                )?;
            }
        }
    }
    File::create_new(dest)?.write_all(csv.as_bytes())?;
    Ok(())
}
