use scoria::{
    crypto::SecretKey,
    photo::{self, Item, Size},
    quick_config::Area,
};
use serde_json::{Value, json};
use std::{io::Cursor, process::Command, sync::atomic::AtomicBool};
struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("scoria-photo-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn png() -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(8, 4, image::Rgba([220, 30, 10, 255]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn main_photo_geometry_and_remote_consent_match_original_source() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = json!([
        {"w":1280,"h":840,"bar":0,"natural":{"width":96,"height":64}},
        {"w":1280,"h":840,"bar":0,"natural":{"width":640,"height":360}},
        {"w":960,"h":640,"bar":36,"natural":{"width":4000,"height":2000}},
        {"w":340,"h":220,"bar":36,"natural":{"width":20,"height":1200}}
    ]);
    let urls = json!([
        "https://abc.mm.bing.net/th?id=x",
        "https://th.bing.com/th/a",
        "HTTPS://I2.YTIMG.COM/VI/test/a.jpg",
        "https://i.ytimg.com/vi_webp/test/a.webp",
        "https://upload.wikimedia.org/wikipedia/a.jpg",
        "https://encrypted-tbn0.gstatic.com/images?q=a",
        "http://abc.mm.bing.net/th?id=x",
        "https://abc.mm.bing.net:443/th?id=x",
        "https://abc.mm.bing.net.evil/th?id=x",
        "https://i22.ytimg.com/vi/a",
        "https://upload.wikimedia.org/private/a.jpg",
        "https://example.test/steal?chat=secret",
        "https://user@th.bing.com/th?id=a"
    ]);
    let script = r#"const fs=require('node:fs'),vm=require('node:vm'),root=process.argv[1],cases=JSON.parse(process.argv[2]),urls=JSON.parse(process.argv[3]);
    let code=fs.readFileSync(root+'/src/blocks/photo-viewer.js','utf8');const context={window:{},document:{}};vm.createContext(context);vm.runInContext(code,context);
    const geometry=cases.map(c=>{Object.assign(context,{innerWidth:c.w,innerHeight:c.h,getComputedStyle:()=>({getPropertyValue:()=>c.bar})});return context.window.PhotoViewer.prototype.target.call({size:()=>c.natural},0)});
    code=fs.readFileSync(root+'/src/blocks/media-embed.js','utf8');code=code.slice(0,code.indexOf('function make'));code+='globalThis.allowed=trusted;})();';vm.runInContext(code,context);
    console.log(JSON.stringify({geometry,trusted:urls.map(u=>context.allowed(u))}));"#;
    let output = Command::new("node")
        .args(["-e", script])
        .arg(root)
        .arg(cases.to_string())
        .arg(urls.to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases
        .as_array()
        .unwrap()
        .iter()
        .zip(expected["geometry"].as_array().unwrap())
    {
        let natural = Size {
            width: case["natural"]["width"].as_f64().unwrap(),
            height: case["natural"]["height"].as_f64().unwrap(),
        };
        let target = photo::main_target(
            Size {
                width: case["w"].as_f64().unwrap(),
                height: case["h"].as_f64().unwrap(),
            },
            case["bar"].as_f64().unwrap(),
            natural,
        );
        for (actual, expected) in [(target.image, expected), (target.frame, &expected["frame"])] {
            for (actual, key) in [
                (actual.x, "left"),
                (actual.y, "top"),
                (actual.width, "width"),
                (actual.height, "height"),
            ] {
                assert_eq!(actual, expected[key].as_f64().unwrap());
            }
        }
    }
    for (url, expected) in urls
        .as_array()
        .unwrap()
        .iter()
        .zip(expected["trusted"].as_array().unwrap())
    {
        assert_eq!(
            photo::automatic_thumbnail(url.as_str().unwrap()),
            expected.as_bool().unwrap(),
            "{url}"
        );
    }
    assert!(photo::automatic_thumbnail("data:image/png;base64,AAAA"));
    assert!(photo::automatic_thumbnail(
        "ogpic://chat/owned/0123456789abcdef0123.webp"
    ));
    let parsed = photo::message_items(
        &json!({"role":"assistant","content":"[![Alt photo](https://example.test/p.png \"Title\")](https://www.example.com/source)"}),
    );
    assert_eq!(parsed[0].name, "Alt photo");
    assert_eq!(parsed[0].href, "https://www.example.com/source");
    assert!(!photo::automatic_thumbnail(&parsed[0].url));
}

#[test]
fn photo_source_link_labels_match_original_link_chip() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let urls = json!([
        "https://www.example.com/photo",
        "www.Example.co.uk/photo",
        "https://www2.example.com/photo",
        "https://127.0.0.1:8000/photo",
        "https://example.com:443/photo",
        "https://[::1]:443/photo",
        "https://youtu.be/id",
        "https://ab.io/p",
        "https://long.subdomain.with.more.than.twenty.eight.characters.example.com/photo",
        "https://пример.рф/photo"
    ]);
    let script = r#"const fs=require('node:fs'),vm=require('node:vm'),root=process.argv[1],urls=JSON.parse(process.argv[2]);let code=fs.readFileSync(root+'/src/ui/link-chip.js','utf8');code=code.slice(0,code.indexOf('function find'));code+='globalThis.label=label;})();';const context={};vm.createContext(context);vm.runInContext(code,context);console.log(JSON.stringify(urls.map(u=>context.label(u))));"#;
    let output = Command::new("node")
        .args(["-e", script])
        .arg(root)
        .arg(urls.to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<String> = serde_json::from_slice(&output.stdout).unwrap();
    for (url, expected) in urls.as_array().unwrap().iter().zip(expected) {
        assert_eq!(
            photo::source_link(url.as_str().unwrap()).unwrap().1,
            expected,
            "{url}"
        );
    }
    assert!(photo::source_link("javascript:alert(1)").is_none());
    assert!(photo::source_link("file:///tmp/owned").is_none());
}

#[test]
fn original_photo_frame_and_window_placement_differential() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = vec![
        json!({"area":{"x":0,"y":0,"width":1600,"height":1000},"owner":{"x":610,"y":190,"width":380,"height":540},"natural":{"width":8,"height":4},"zoom":1}),
        json!({"area":{"x":-1600,"y":-1000,"width":1600,"height":1000},"owner":{"x":-1590,"y":-990,"width":380,"height":540},"natural":{"width":1920,"height":1080},"zoom":1}),
        json!({"area":{"x":0,"y":0,"width":3200,"height":2000},"owner":{"x":3000,"y":1800,"width":760,"height":1080},"natural":{"width":200,"height":1400},"zoom":2}),
        json!({"area":{"x":0,"y":0,"width":300,"height":250},"owner":{"x":0,"y":0,"width":380,"height":540},"natural":{"width":3000,"height":2000},"zoom":1}),
    ];
    let script = r#"const fs=require('node:fs'),vm=require('node:vm'),root=process.argv[1],cases=JSON.parse(process.argv[2]);
const noop=()=>{},node={addEventListener:noop},page={window:{photoView:{onShow:noop,onPlaced:noop,onLeave:noop}},document:{querySelector:()=>node,addEventListener:noop}};vm.createContext(page);
let code=fs.readFileSync(root+'/src/blocks/quick-photo.js','utf8'),at=code.lastIndexOf('})();');code=code.slice(0,at)+'globalThis.reference={box,sharper,setMax:v=>max=v};'+code.slice(at);vm.runInContext(code,page);
const context={module:{exports:{}},require:n=>n==='electron'?{app:{getPath:()=>'/owned'}}:n==='./lang'?{}:require(n),process:{platform:'linux',argv:[]},setTimeout:noop,clearTimeout:noop};vm.createContext(context);
vm.runInContext(fs.readFileSync(root+'/desktop/quick.js','utf8')+`\nmodule.exports.photoTest=(area,owner,size,z)=>{let result;zoom=z;viewing={area,max:{width:Math.floor(area.width*.74/z),height:Math.floor(area.height*.74/z)},cx:owner.x+owner.width/2,cy:owner.y+owner.height/2};photo={webContents:{getZoomFactor:()=>z,send:()=>{}},setBounds:v=>result=v,isVisible:()=>true,focus:()=>{}};photoSize(size.width,size.height);return result;}`,context);
console.log(JSON.stringify(cases.map(c=>{page.reference.setMax({width:Math.floor(c.area.width*.74/c.zoom),height:Math.floor(c.area.height*.74/c.zoom)});const frame=page.reference.box(c.natural);return {frame,bounds:context.module.exports.photoTest(c.area,c.owner,frame,c.zoom)};})));"#;
    let output = Command::new("node")
        .args(["-e", script])
        .arg(root)
        .arg(serde_json::to_string(&cases).unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        let area: Area = serde_json::from_value(case["area"].clone()).unwrap();
        let owner: Area = serde_json::from_value(case["owner"].clone()).unwrap();
        let zoom = case["zoom"].as_f64().unwrap();
        let natural = Size {
            width: case["natural"]["width"].as_f64().unwrap(),
            height: case["natural"]["height"].as_f64().unwrap(),
        };
        let frame = photo::frame(natural, photo::maximum(area, zoom));
        for key in ["width", "height"] {
            assert_eq!(
                serde_json::to_value(frame).unwrap()[key].as_f64(),
                expected["frame"][key].as_f64()
            );
        }
        let bounds = serde_json::to_value(photo::placement(area, owner, frame, zoom)).unwrap();
        for key in ["x", "y", "width", "height"] {
            assert_eq!(bounds[key].as_f64(), expected["bounds"][key].as_f64());
        }
    }
}

#[test]
fn owned_picture_loading_authentication_scope_and_cancellation() {
    let temp = Temp::new();
    let chat = "owned-chat";
    let name = "0123456789abcdef0123.webp";
    let pictures = temp.0.join("pictures").join(chat);
    std::fs::create_dir_all(&pictures).unwrap();
    let key = SecretKey::random();
    std::fs::write(pictures.join(name), key.seal_media(&png()).unwrap()).unwrap();
    let item = Item {
        url: format!("ogpic://chat/{chat}/{name}"),
        ..Default::default()
    };
    let cancel = AtomicBool::new(false);
    assert!(photo::load(&temp.0, Some(chat), &item, None, &cancel).is_err());
    assert!(photo::load(&temp.0, Some("another-chat"), &item, Some(&key), &cancel).is_err());
    assert!(
        photo::load(
            &temp.0,
            Some(chat),
            &item,
            Some(&SecretKey::random()),
            &cancel
        )
        .is_err()
    );
    let decoded = photo::load(&temp.0, Some(chat), &item, Some(&key), &cancel).unwrap();
    assert_eq!(
        decoded.natural,
        Size {
            width: 8.,
            height: 4.
        }
    );
    assert_eq!(
        &decoded.frames[0].buffer().as_raw()[..4],
        &[10, 30, 220, 255]
    );
    cancel.store(true, std::sync::atomic::Ordering::Release);
    assert!(photo::load(&temp.0, Some(chat), &item, Some(&key), &cancel).is_err());
    assert!(
        photo::picture_path(
            &temp.0,
            "ogpic://chat/../0123456789abcdef0123.webp",
            Some("..")
        )
        .is_err()
    );
    assert!(
        photo::picture_path(
            &temp.0,
            "ogpic://chat/owned-chat/0123456789abcdef0123.webp/extra",
            Some(chat)
        )
        .is_err()
    );
}
#[cfg(unix)]
#[test]
fn owned_photo_path_refuses_directory_and_file_symlinks() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new();
    let outside = temp.0.join("outside");
    std::fs::create_dir(&outside).unwrap();
    let name = "0123456789abcdef0123.webp";
    std::fs::write(outside.join(name), png()).unwrap();
    let pictures = temp.0.join("pictures");
    symlink(&outside, &pictures).unwrap();
    let address = format!("ogpic://chat/test/{name}");
    assert!(photo::picture_path(&temp.0, &address, Some("test")).is_err());
    std::fs::remove_file(&pictures).unwrap();
    std::fs::create_dir(&pictures).unwrap();
    symlink(&outside, pictures.join("test")).unwrap();
    assert!(photo::picture_path(&temp.0, &address, Some("test")).is_err());
    std::fs::remove_file(pictures.join("test")).unwrap();
    std::fs::create_dir(pictures.join("test")).unwrap();
    symlink(outside.join(name), pictures.join("test").join(name)).unwrap();
    assert!(photo::picture_path(&temp.0, &address, Some("test")).is_err());
}

#[test]
fn original_and_native_message_image_records_form_ordered_deduplicated_stacks() {
    let original = json!({"role":"user","attachments":[{"name":"original.png","image":true}],"content":[{"type":"text","text":"Question"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}]});
    let items = photo::message_items(&original);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name, "original.png");
    let native = json!({"role":"user","attachments":[{"name":"native.png","image":true,"payload":{"type":"image","url":"data:image/png;base64,AA=="}}],"content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}]});
    assert_eq!(photo::message_items(&native).len(), 1);
    let assistant = json!({"role":"assistant","text":"![shown](ogpic://chat/owned-chat/0123456789abcdef0123.webp)","images":[{"url":"ogpic://chat/owned-chat/0123456789abcdef0123.webp","label":"Source picture"}]});
    let items = photo::message_items(&assistant);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name, "Source picture");
    let anthropic = json!({"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AA=="}}]});
    assert_eq!(
        photo::message_items(&anthropic)[0].url,
        "data:image/png;base64,AA=="
    );
}

#[test]
fn animated_photos_keep_timing_bgra_frames_and_decoder_limits() {
    let mut bytes = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
        let frames = [[220, 30, 10, 255], [20, 40, 230, 255]]
            .into_iter()
            .map(|pixel| {
                image::Frame::from_parts(
                    image::RgbaImage::from_pixel(8, 4, image::Rgba(pixel)),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(40, 1),
                )
            });
        encoder.encode_frames(frames).unwrap();
    }
    let decoded = photo::decode(&bytes, &AtomicBool::new(false)).unwrap();
    assert_eq!(decoded.frames.len(), 2);
    assert_eq!(decoded.frames[0].delay().numer_denom_ms(), (40, 1));
    assert_eq!(
        &decoded.frames[1].buffer().as_raw()[..4],
        &[230, 40, 20, 255]
    );
    let mut out = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(20000, 1, image::Rgba([0, 0, 0, 255]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    assert!(photo::decode(out.get_ref(), &AtomicBool::new(false)).is_err());
}

#[test]
fn web_photos_are_real_bounded_requests_and_reject_local_file_urls() {
    use std::io::{Read, Write};
    let temp = Temp::new();
    let picture = temp.0.join("private.png");
    std::fs::write(&picture, png()).unwrap();
    let cancel = AtomicBool::new(false);
    assert!(
        photo::bytes(
            &temp.0,
            None,
            &format!("file://{}", picture.display()),
            None,
            &cancel
        )
        .is_err()
    );
    assert!(photo::bytes(&temp.0, None, "data:text/html;base64,AA==", None, &cancel).is_err());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = std::thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        assert!(peer.read(&mut request).unwrap() > 0);
        let body = png();
        write!(peer,"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
        peer.write_all(&body).unwrap();
    });
    let item = Item {
        url: format!("http://{address}/owned-photo"),
        ..Default::default()
    };
    assert_eq!(
        photo::load(&temp.0, None, &item, None, &cancel)
            .unwrap()
            .natural,
        Size {
            width: 8.,
            height: 4.
        }
    );
    worker.join().unwrap();
}
