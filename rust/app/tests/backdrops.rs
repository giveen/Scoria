use base64::{Engine, engine::general_purpose::STANDARD};
use image::{Rgb, RgbImage};
use scoria::{
    backdrops::{Backdrops, MAX_PICTURES},
    store::Store,
};
use serde_json::json;
use std::{fs, path::PathBuf};

struct Fixture {
    root: PathBuf,
    store: Store,
    service: Backdrops,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-backdrop-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let store = Store::new(root.join("profile/store"));
        let service = Backdrops::new(store.clone(), vec![root.join("profile")]);
        Self {
            root,
            store,
            service,
        }
    }
    fn picture(&self, name: &str, w: u32, h: u32) -> PathBuf {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        RgbImage::from_pixel(w, h, Rgb([255, 122, 61]))
            .save(&path)
            .unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn decode(url: &str) -> image::DynamicImage {
    image::load_from_memory(&STANDARD.decode(url.split_once(',').unwrap().1).unwrap()).unwrap()
}

#[test]
fn fit_crops_center_square_and_limits_full_picture_without_enlarging_small_images() {
    let f = Fixture::new();
    let mut image = RgbImage::from_pixel(3000, 1000, Rgb([0, 0, 255]));
    for x in 1000..2000 {
        for y in 0..1000 {
            image.put_pixel(x, y, Rgb([255, 122, 61]));
        }
    }
    let path = f.root.join("wide.png");
    image.save(&path).unwrap();
    assert_eq!(f.service.add(&[path], "dark").unwrap().added, 1);
    let s = f.service.snapshot().unwrap();
    assert_eq!(
        (
            s.items[0]["width"].as_u64().unwrap(),
            s.items[0]["height"].as_u64().unwrap()
        ),
        (2560, 853)
    );
    let thumb = decode(s.items[0]["thumb"].as_str().unwrap());
    assert_eq!((thumb.width(), thumb.height()), (120, 120));
    assert!(
        thumb
            .to_rgb8()
            .pixels()
            .all(|pixel| pixel.0 == [255, 122, 61])
    );
    let id = s.picked("dark");
    let full = decode(&s.pictures[id]);
    assert_eq!((full.width(), full.height()), (2560, 853));
    let small = f.picture("small.png", 48, 32);
    f.service.add(&[small], "light").unwrap();
    let s = f.service.snapshot().unwrap();
    assert_eq!(s.items[1]["width"], 48);
    assert_eq!(s.items[1]["height"], 32);
}

#[test]
fn selections_are_per_theme_survive_deleted_sources_and_removal_clears_both() {
    let f = Fixture::new();
    let path = f.picture("small.png", 48, 32);
    f.service.add(std::slice::from_ref(&path), "dark").unwrap();
    fs::remove_file(path).unwrap();
    let s = f.service.snapshot().unwrap();
    let id = s.picked("dark").to_owned();
    assert!(!id.is_empty());
    assert!(s.picked("light").is_empty());
    f.service.pick(&id, "light").unwrap();
    f.service.pick("", "dark").unwrap();
    let fresh = Backdrops::new(f.store.clone(), vec![f.root.join("profile")]);
    let s = fresh.snapshot().unwrap();
    assert!(s.picked("dark").is_empty());
    assert_eq!(s.picked("light"), id);
    assert!(s.pictures.contains_key(&id));
    fresh.pick(&id, "dark").unwrap();
    fresh.remove(&id).unwrap();
    let s = fresh.snapshot().unwrap();
    assert!(s.items.is_empty());
    assert!(s.picked("dark").is_empty());
    assert!(s.picked("light").is_empty());
    assert!(f.store.read(&format!("backdrops/{id}")).unwrap().is_none());
    assert!(fresh.pick("missing", "dark").is_err());
    assert!(fresh.pick("", "system").is_err());
}

#[test]
fn count_limit_bad_files_and_private_profile_are_rejected_without_losing_existing_items() {
    let f = Fixture::new();
    let path = f.picture("small.png", 8, 8);
    let bad = f.root.join("bad.png");
    fs::write(&bad, b"not an image").unwrap();
    let secret = f.picture("profile/private.png", 8, 8);
    let result = f.service.add(&[bad, secret], "dark").unwrap();
    assert_eq!((result.added, result.bad, result.left), (0, 2, 0));
    let result = f
        .service
        .add(&vec![path.clone(); MAX_PICTURES + 2], "dark")
        .unwrap();
    assert_eq!(
        (result.added, result.bad, result.left),
        (MAX_PICTURES, 0, 2)
    );
    let result = f.service.add(&[path], "dark").unwrap();
    assert_eq!((result.added, result.bad, result.left), (0, 0, 1));
    assert_eq!(f.service.snapshot().unwrap().items.len(), MAX_PICTURES);
}

#[test]
fn legacy_index_payload_and_extra_fields_are_retained() {
    let f = Fixture::new();
    let path = f.picture("small.png", 8, 8);
    f.service.add(&[path], "dark").unwrap();
    let mut index = f.store.read("backdrops/index").unwrap().unwrap();
    let id = index["items"][0]["id"].as_str().unwrap().to_owned();
    index["future"] = json!({"retained":true});
    f.store.write("backdrops/index", &index).unwrap();
    f.store
        .write(
            "backdrops/picks",
            &json!({"dark":id,"light":"","future":"retained"}),
        )
        .unwrap();
    f.service.pick("", "dark").unwrap();
    assert_eq!(
        f.store.read("backdrops/picks").unwrap().unwrap()["future"],
        "retained"
    );
    f.service.remove(&id).unwrap();
    assert_eq!(
        f.store.read("backdrops/index").unwrap().unwrap()["future"]["retained"],
        true
    );
}

#[test]
fn invalid_or_reserved_picture_ids_cannot_remove_the_index_or_selection_store() {
    let f = Fixture::new();
    let index = json!({"version":1,"items":[{"id":"index","thumb":"data:image/webp;base64,AA=="},{"id":"picks","thumb":"data:image/webp;base64,AA=="},{"id":"../index","thumb":"data:image/webp;base64,AA=="}]});
    f.store.write("backdrops/index", &index).unwrap();
    f.store
        .write("backdrops/picks", &json!({"dark":"index"}))
        .unwrap();
    assert!(f.service.snapshot().unwrap().items.is_empty());
    for id in ["index", "picks", "../index"] {
        f.service.remove(id).unwrap();
    }
    assert_eq!(f.store.read("backdrops/index").unwrap().unwrap(), index);
    assert_eq!(
        f.store.read("backdrops/picks").unwrap().unwrap()["dark"],
        "index"
    );
}
