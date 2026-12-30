use std::{env, fs, path::PathBuf, process::Command};

fn colour(x: f32, y: f32, paused: bool) -> Option<[u8; 3]> {
    let dx = ((x - 16.).abs() - 8.).max(0.);
    let dy = ((y - 16.).abs() - 8.).max(0.);
    if dx * dx + dy * dy > 54. {
        return None;
    }
    if paused {
        if (8.0..24.0).contains(&y) && ((9.0..14.0).contains(&x) || (18.0..23.0).contains(&x)) {
            return Some([255, 231, 165]);
        }
        return Some([85, 58, 27]);
    }
    let check = (x - 19.0).abs() + y - 25.0;
    if (-2.4..2.4).contains(&check) && x + y > 33.0 && x - y < 10.0 {
        return Some([103, 255, 194]);
    }
    let f = (6.6..11.4).contains(&x) && (6.4..25.5).contains(&y)
        || (7.0..23.2).contains(&x) && (6.4..10.6).contains(&y)
        || (7.0..18.2).contains(&x) && (13.7..17.8).contains(&y);
    Some(if f {
        [255, 255, 255]
    } else {
        [34, (107.0 - y * 1.5) as u8, 226]
    })
}

fn bitmap(size: u32, paused: bool) -> Vec<u8> {
    let mut image = Vec::new();
    for x in [
        40,
        size,
        2 * size,
        0x20_0001,
        0,
        4 * size * size,
        0,
        0,
        0,
        0,
    ] {
        image.extend(x.to_le_bytes());
    }
    for y in (0..size).rev() {
        for x in 0..size {
            let mut channel = [0u32; 3];
            let mut count = 0;
            let at = |v: u32| (v as f32 + 0.5) * 8.0 / size as f32;
            for j in 0..4 {
                for i in 0..4 {
                    if let Some(rgb) = colour(at(4 * x + i), at(4 * y + j), paused) {
                        count += 1;
                        for c in 0..3 {
                            channel[c] += rgb[c] as u32;
                        }
                    }
                }
            }
            for sum in channel.iter().rev() {
                image.push((sum / count.max(1)) as u8);
            }
            image.push((count * 255 / 16) as u8);
        }
    }
    image.resize(image.len() + (size * size.div_ceil(32) * 4) as usize, 0);
    image
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in ["active", "paused"] {
        fs::write(
            out.join(format!("{name}.dib")),
            bitmap(32, name == "paused"),
        )
        .unwrap();
    }
    let sizes = [16, 24, 32, 48, 64];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for s in sizes {
        let img = bitmap(s, false);
        ico.extend([s as u8, s as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((img.len() as u32).to_le_bytes());
        ico.extend(((6 + 16 * sizes.len() + images.len()) as u32).to_le_bytes());
        images.extend(img);
    }
    ico.extend(images);
    fs::write(out.join("fastkey.ico"), ico).unwrap();
    fs::write(out.join("app.rc"), "1 ICON \"fastkey.ico\"\n").unwrap();
    let (tool, args, res) = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        ("rc.exe", vec!["/nologo", "/foapp.res", "app.rc"], "app.res")
    } else {
        (
            "windres",
            vec!["app.rc", "-O", "coff", "-o", "app.o"],
            "app.o",
        )
    };
    if Command::new(tool)
        .current_dir(&out)
        .args(args)
        .status()
        .is_ok_and(|s| s.success())
    {
        println!(
            "cargo:rustc-link-arg-bin=fastkey={}",
            out.join(res).display()
        );
    } else {
        println!("cargo:warning=No resource compiler. The tray icon will still be available.");
    }
}
