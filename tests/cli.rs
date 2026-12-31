use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

fn run(dir: &Path, args: &[&str], code: i32) -> Output {
    let p = Command::new(env!("CARGO_BIN_EXE_itb"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(p.status.code(), Some(code), "{args:?}: {p:?}");
    p
}

fn report(dir: &Path, args: &[&str], code: i32) -> Value {
    let p = run(dir, args, code);
    assert!(p.stderr.is_empty(), "{p:?}");
    assert_eq!(p.stdout.iter().filter(|&&x| x == b'\n').count(), 1);
    assert!(!p.stdout.contains(&27));
    let v: Value = serde_json::from_slice(&p.stdout).unwrap();
    if code != 0 {
        assert_eq!(v["schema_version"], "itb.error.v1");
        assert_eq!(v["error"]["retryable"], false);
    }
    v
}

fn fixture(dir: &Path, name: &str, n: u32, pixel: [u8; 4]) {
    let mut e = png::Encoder::new(fs::File::create(dir.join(name)).unwrap(), n, n);
    e.set_color(png::ColorType::Rgba);
    let mut writer = e.write_header().unwrap();
    writer
        .write_image_data(&pixel.repeat((n * n) as usize))
        .unwrap();
    writer.finish().unwrap();
}

#[test]
fn options_and_errors() {
    let d = tempdir().unwrap();
    let dir = d.path();
    for args in [
        "--what --json",
        "inspect --old --json",
        "--json inspect --plain a",
        "--quiet inspect a --verbose --json",
        "--color never inspect a --color=always --json",
        "inspect --json --hash sha1 --no-hash a",
        "compress a --json -q 80 -q 30",
        "compress a -q 0 --json",
        "compress a --json --quality 101",
        "compress a -o out.jpg --in-place --json",
        "compress --in-place --if-exists fail a --json",
        "compress a --json -o",
        "compare a --json",
    ] {
        let v = report(dir, &args.split_whitespace().collect::<Vec<_>>(), 1);
        assert_eq!(v["error"]["code"], "E_INVALID_ARGUMENT", "{args}");
    }
    assert_eq!(
        report(dir, &["inspect", "--json", "x"], 1)["error"]["code"],
        "E_FILE_NOT_FOUND"
    );
    let p = run(dir, &["inspect", "--", "--json"], 1);
    assert!(p.stdout.is_empty() && !p.stderr.is_empty());
    assert!(fs::read_dir(dir).unwrap().next().is_none());
}

#[test]
fn inspection_and_plain_bytes() {
    let d = tempdir().unwrap();
    let dir = d.path();
    fixture(dir, "--json", 19, [2, 3, 4, 0]);
    let digest = Sha256::digest(fs::read(dir.join("--json")).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let p = run(dir, &["inspect", "--plain", "--", "--json"], 0);
    assert_eq!(p.stdout, format!("{digest}\n").as_bytes());
    assert!(p.stderr.is_empty());
    let v = report(
        dir,
        &[
            "--json",
            "inspect",
            "--strict",
            "--full-decode",
            "--",
            "--json",
        ],
        0,
    );
    assert_eq!(v["schema_version"], "itb.inspect.v3");
    assert_eq!(v["hashes"]["sha256"], digest);
    assert_eq!(v["image"]["full_decode_ok"], true);
    assert_eq!(v["image"]["has_alpha"], true);
    assert_eq!(v["content"]["extension_matches"], false);
    fs::write(dir.join("bad"), b"not an image").unwrap();
    let v = report(dir, &["inspect", "bad", "--json", "--no-hash"], 0);
    assert!(v.get("hashes").is_none());
    assert_eq!(v["content"]["recognized"], false);
    report(dir, &["inspect", "bad", "--strict", "--json"], 1);
}

#[test]
fn dimensions_and_premultiplied_alpha() {
    let d = tempdir().unwrap();
    let dir = d.path();
    for n in [10, 11, 160, 161] {
        fixture(dir, "a.png", n, [255, 0, 0, 0]);
        fixture(dir, "b.png", n, [0, 255, 255, 0]);
        let v = report(
            dir,
            &["compare", "a.png", "b.png", "--metrics", "psnr", "--json"],
            0,
        );
        assert_eq!(v["psnr_infinite"], true);
        assert!(v.get("psnr").is_none() && v.get("ms_ssim").is_none());
        let v = report(
            dir,
            &["--json", "compare", "a.png", "b.png", "--metrics", "ssim"],
            i32::from(n < 11),
        );
        if n >= 11 {
            assert_eq!(v["ssim"], 1.0);
            assert!(v.get("psnr_infinite").is_none());
        }
        let v = report(
            dir,
            &["compare", "a.png", "b.png", "--json"],
            i32::from(n < 161),
        );
        if n >= 161 {
            assert_eq!(v["ms_ssim"], 1.0);
        }
    }
    fixture(dir, "b.png", 161, [255, 255, 255, 128]);
    let v = report(
        dir,
        &["compare", "a.png", "b.png", "--metrics", "psnr", "--json"],
        0,
    );
    assert!((v["psnr"].as_f64().unwrap() - 20.0 * (255f64 / 128.0).log10()).abs() < 1e-9);
    fixture(dir, "b.png", 162, [1; 4]);
    report(dir, &["--json", "compare", "a.png", "b.png"], 1);
}

#[test]
fn help_and_version() {
    let d = tempdir().unwrap();
    let p = run(d.path(), &["--version"], 0);
    assert_eq!(
        p.stdout,
        format!("itb v{}\n", env!("CARGO_PKG_VERSION")).as_bytes()
    );
    for cmd in [
        "inspect",
        "compare",
        "compress",
        "convert",
        "resize",
        "rotate",
        "crop",
        "grayscale",
        "watermark",
    ] {
        let p = run(d.path(), &[cmd, "--help"], 0);
        let text = String::from_utf8(p.stdout).unwrap();
        assert!(text.contains("--json") && text.contains("示例"));
        assert!(p.stderr.is_empty());
    }
}
