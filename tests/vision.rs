mod common;
use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage};
use serde_json::{json, Value};
use std::{fs, io::Cursor, path::Path};

fn raster(w: u32, h: u32, fmt: ImageFormat) -> Vec<u8> {
    let image = RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([
            x.wrapping_mul(37) as u8,
            y.wrapping_mul(23) as u8,
            (x ^ y) as u8,
        ])
    });
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut out, fmt)
        .unwrap();
    out.into_inner()
}
fn mcp(r: &Path, args: Value, structured: bool) -> Value {
    let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
      "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
      "name":"io_read","arguments":args}});
    let mut opts = vec!["mcp", "--root", "."];
    if structured {
        opts.push("--structured-only");
    }
    let response = pipe(r, &opts, format!("{rpc}\n").as_bytes());
    let got: Value = serde_json::from_slice(&response.stdout).unwrap();
    assert!(got["result"].is_object(), "{got}");
    got["result"].clone()
}
#[test]
fn preview_is_explicit_small_non_upscaled_and_a_single_native_image_in_mcp() {
    let w = workspace();
    let r = w.path();
    let bytes = raster(640, 320, ImageFormat::Jpeg);
    fs::write(r.join("shot.jpg"), &bytes).unwrap();
    let mut answer = run(r, &["read", "shot.jpg", "--max-edge", "160"]);
    assert_eq!(answer["preview"], true);
    assert_eq!(answer["width"], 160);
    assert_eq!(answer["height"], 80);
    assert_eq!(answer["source_width"], 640);
    assert_eq!(answer["source_height"], 320);
    assert_eq!(answer["size_bytes"], bytes.len());
    let data = answer.as_object_mut().unwrap().remove("data_b64").unwrap();
    let thumb = STANDARD.decode(data.as_str().unwrap()).unwrap();
    assert_eq!(answer["image_bytes"], thumb.len());
    assert_eq!(
        image::load_from_memory(&thumb).unwrap().dimensions(),
        (160, 80)
    );
    assert_eq!(answer["mime_type"], "image/jpeg");
    for structured in [true, false] {
        let wire = mcp(r, json!({"resource":"shot.jpg","max_edge":160}), structured);
        assert_eq!(wire["isError"], false);
        assert_eq!(wire["structuredContent"], answer);
        let blocks = wire["content"].as_array().unwrap();
        assert_eq!(blocks.len(), if structured { 1 } else { 2 });
        let last = blocks.last().unwrap();
        assert_eq!(last["data"], data);
        assert_eq!(last["type"], "image");
        assert_eq!(last["mimeType"], "image/jpeg");
    }
    let raw = run(r, &["read", "shot.jpg", "--view", "image"]);
    assert_eq!(
        STANDARD.decode(raw["data_b64"].as_str().unwrap()).unwrap(),
        bytes
    );
    assert_eq!(fs::read(r.join("shot.jpg")).unwrap(), bytes);
    let large = run(r, &["read", "shot.jpg", "--max-edge", "1200"]);
    assert_eq!(large["width"], 640);
    assert_eq!(large["height"], 320);
}
#[test]
fn preview_honors_orientation_strips_embedded_metadata_and_fits_the_whole_image() {
    let w = workspace();
    let r = w.path();
    let mut jpeg = raster(600, 400, ImageFormat::Jpeg);
    let exif =
        b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0secret-gps";
    let mut app = vec![255, 225];
    app.extend(((exif.len() + 2) as u16).to_be_bytes());
    app.extend(exif);
    jpeg.splice(2..2, app);
    fs::write(r.join("a.jpg"), jpeg).unwrap();
    let out = cmd(
        r,
        &[
            "read",
            "a.jpg",
            "--view",
            "image",
            "--max-edge",
            "480",
            "--max-bytes",
            "14000",
        ],
    )
    .output()
    .unwrap();
    let v = decode(&out, 0);
    assert!(out.stdout.len() <= 14000);
    let bytes = STANDARD.decode(v["data_b64"].as_str().unwrap()).unwrap();
    assert!(!bytes.windows(10).any(|x| x == b"secret-gps"));
    assert!(!bytes.windows(6).any(|x| x == b"Exif\0\0"));
    let (a, b) = image::load_from_memory(&bytes).unwrap().dimensions();
    assert!(a < b && b <= 480);
    assert_eq!(
        (v["width"].as_u64().unwrap(), v["height"].as_u64().unwrap()),
        (a.into(), b.into())
    );
    let small = cmd(
        r,
        &["read", "a.jpg", "--max-edge", "160", "--max-bytes", "370"],
    )
    .output()
    .unwrap();
    assert_eq!(decode(&small, 2)["error"]["code"], "BUDGET_TOO_SMALL");
}
#[test]
fn preview_rejects_misleading_flags_and_invalid_inputs() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("shot.png"), raster(20, 7, ImageFormat::Png)).unwrap();
    let v = run(r, &["read", "shot.png", "--max-edge", "10"]);
    assert_eq!(v["format"], "png");
    assert_eq!(v["width"], 10);
    let b = STANDARD.decode(v["data_b64"].as_str().unwrap()).unwrap();
    assert_eq!(image::guess_format(&b).unwrap(), ImageFormat::Png);
    for opts in [
        &["--max-edge", "0"][..],
        &["--max-edge", "8193"],
        &["--max-edge", "100", "--lines", "1"],
        &["--max-edge", "10", "--full"],
        &["--max-edge", "20", "--view", "bytes"],
        &["--max-edge", "10", "--ocr"],
        &["--ocr", "--offsets"],
        &["--ocr", "--full"],
        &["--ocr", "--view", "image"],
    ] {
        let mut a = vec!["read", "shot.png"];
        a.extend_from_slice(opts);
        assert_eq!(
            decode(&cmd(r, &a).output().unwrap(), 2)["error"]["code"],
            "INVALID_ARGUMENT"
        );
    }
    fs::write(r.join("fake.png"), b"not an image").unwrap();
    assert_eq!(
        decode(
            &cmd(r, &["read", "fake.png", "--max-edge", "10"])
                .output()
                .unwrap(),
            3
        )["state"],
        "error"
    );
    assert_eq!(
        decode(&cmd(r, &["read", "fake.png", "--ocr"]).output().unwrap(), 3)["state"],
        "error"
    );
    assert_eq!(
        decode(
            &cmd(r, &["read", "shot.png", "--ocr", "--max-scan-bytes", "8"])
                .output()
                .unwrap(),
            5
        )["state"],
        "partial"
    );
    let missing = cmd(r, &["read", "shot.png", "--ocr"])
        .env("SPANPAW_TESSERACT", "relative")
        .output()
        .unwrap();
    assert_eq!(decode(&missing, 3)["error"]["code"], "UNSUPPORTED");
}

#[test]
fn inspect_follows_long_jpeg_segments_past_one_mib() {
    let w = workspace();
    let p = w.path();
    let jpg = raster(713, 251, ImageFormat::Jpeg);
    let mut large = jpg[..2].to_vec();
    for _ in 0..19 {
        large.extend_from_slice(&[0xff, 0xef]);
        large.extend_from_slice(&64002u16.to_be_bytes());
        large.extend(std::iter::repeat_n(7, 64000));
    }
    large.extend_from_slice(&jpg[2..]);
    fs::write(p.join("sample.jpg"), &large).unwrap();
    let info = run(p, &["inspect", "sample.jpg"]);
    assert_eq!(info["format"], "jpeg", "{info}");
    assert_eq!(
        (info["width"].as_u64(), info["height"].as_u64()),
        (Some(713), Some(251))
    );
    assert_eq!(info["size_bytes"], large.len() as u64);
}

#[test]
fn truncated_jpeg_markers_do_not_invent_dimensions() {
    let w = workspace();
    let p = w.path();
    for tag in [
        [0xff, 0xef, 0, 1],
        [0xff, 0xe1, 0xff, 0xff],
        [0xff, 0xda, 0, 4],
        [0xff, 0xc0, 0, 1],
    ] {
        let mut raw = vec![0xff, 0xd8];
        raw.extend_from_slice(&tag);
        raw.resize(8192, 0);
        fs::write(p.join("bad.jpg"), raw).unwrap();
        let v = run(p, &["inspect", "bad.jpg"]);
        assert!(v.get("width").is_none() && v.get("height").is_none(), "{v}");
    }
}
