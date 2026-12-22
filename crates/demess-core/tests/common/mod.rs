use image::{imageops, Rgb, RgbImage};
use std::fs;
use std::path::Path;

/// Una scena inventata, diversa per ogni seme, inquadrata a partire da `shift`.
pub fn scene(seed: u32, shift: u32) -> RgbImage {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    let mut next = |n: u32| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x % n
    };
    let mut img = RgbImage::from_pixel(900, 700, Rgb([120, 130, 140]));
    for _ in 0..170 {
        let (l, t, a, b) = (next(880), next(680), 10 + next(80), 10 + next(80));
        let c = Rgb([next(256) as u8, next(256) as u8, next(256) as u8]);
        for yy in t..(t + b).min(700) {
            for xx in l..(l + a).min(900) {
                img.put_pixel(xx, yy, c);
            }
        }
    }
    imageops::crop_imm(&img, 20 + shift, 20 + shift / 2, 800, 600).to_image()
}

pub fn save(img: &RgbImage, path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    img.save(path).unwrap();
}
