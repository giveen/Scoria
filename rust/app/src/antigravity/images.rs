use super::*;
use base64::Engine;
use std::collections::BTreeSet;
const MOST: usize = 4;
const MAX: u64 = 25 * 1024 * 1024;
pub(super) const MAX_TOTAL: usize = 256 * 1024 * 1024;

pub(super) type Files = Vec<(PathBuf, String)>;
fn remember(files: &mut Files, path: PathBuf, label: String) {
    if let Some(existing) = files.iter_mut().find(|(file, _)| file == &path) {
        existing.1 = label;
    } else {
        files.push((path, label));
    }
}
pub(super) fn note(update: &Value, files: &mut Files, images: &mut Vec<Value>) {
    if update["kind"] != "read"
        && (update["status"] == "completed" || update["sessionUpdate"] == "tool_call")
    {
        let mut paths = update["locations"]
            .as_array()
            .map(|locations| {
                locations
                    .iter()
                    .filter_map(|loc| loc["path"].as_str())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if let Some(path) = update["args"]["Path"]
            .as_str()
            .or_else(|| update["rawInput"]["Path"].as_str())
        {
            paths.push(path);
        }
        for path in paths {
            if helpers::image_type(path).is_some() {
                remember(files, PathBuf::from(path), String::new());
            }
        }
    }
    if let Some(blocks) = update["content"].as_array() {
        for block in blocks {
            images.extend(helpers::image_blocks(block.get("content").unwrap_or(block)));
        }
    }
}
pub(super) fn collect(
    content: &mut String,
    images: &mut Vec<Value>,
    mut files: Files,
    cwd: &Path,
    id: &str,
) -> Result<()> {
    let markdown =
        regex::Regex::new(r"!\[([^\]]*)\]\(([^)\s]+)\)").expect("static image expression");
    let clean = |target: &str| {
        PathBuf::from(
            target
                .trim_matches(['<', '>'])
                .strip_prefix("file://")
                .unwrap_or(target.trim_matches(['<', '>'])),
        )
    };
    for captures in markdown.captures_iter(content) {
        let path = clean(&captures[2]);
        if path.is_absolute() && helpers::image_type(&path.to_string_lossy()).is_some() {
            remember(&mut files, path, captures[1].into());
        }
    }
    // Resolve both roots and candidates, so generated symlinks cannot read outside
    // the working directory or this exact harness session's artifact directories.
    let mut folders = vec![cwd.to_path_buf()];
    if matches!(
        Path::new(id).components().collect::<Vec<_>>().as_slice(),
        [std::path::Component::Normal(_)]
    ) {
        folders.extend([
            home().join(".gemini/antigravity-cli/brain").join(id),
            home().join(".gemini/antigravity/brain").join(id),
            home().join(".gemini/antigravity-cli/artifacts").join(id),
        ]);
    }
    let roots = folders
        .into_iter()
        .filter_map(|path| path.canonicalize().ok())
        .collect::<Vec<_>>();
    if images
        .iter()
        .map(|image| image["url"].as_str().map_or(0, str::len))
        .sum::<usize>()
        > MAX_TOTAL
    {
        bail!("Antigravity generated images exceed the 256 MiB total size limit");
    }
    let mut attached = images
        .iter()
        .filter_map(|image| image["url"].as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let mut read = BTreeSet::new();
    for (path, label) in files {
        if images.len() >= MOST {
            break;
        }
        let Ok(canonical) = path.canonicalize() else {
            continue;
        };
        if !roots.iter().any(|root| canonical.starts_with(root)) {
            continue;
        }
        let Some(mime) = helpers::image_type(&path.to_string_lossy()) else {
            continue;
        };
        let Ok(metadata) = std::fs::metadata(&canonical) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > MAX {
            continue;
        }
        // A single opened handle and bounded read also cover growth after metadata.
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(nix::libc::O_NOFOLLOW);
        }
        let Ok(file) = options.open(&canonical) else {
            continue;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let Ok(opened) = file.metadata() else {
                continue;
            };
            if opened.dev() != metadata.dev() || opened.ino() != metadata.ino() {
                continue;
            }
        }
        let mut bytes = Vec::new();
        use std::io::Read;
        if file.take(MAX + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX {
            continue;
        }
        let url = format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        );
        read.insert(path.clone());
        if attached.insert(url.clone()) {
            let label = if label.is_empty() {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            } else {
                label
            };
            images.push(json!({"label":helpers::cut(&label,80),"url":url}));
        }
    }
    if !images.is_empty() {
        *content = markdown
            .replace_all(content, |captures: &regex::Captures<'_>| {
                if read.contains(&clean(&captures[2])) {
                    captures[1].to_owned()
                } else {
                    captures[0].to_owned()
                }
            })
            .into_owned();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generated_images_respect_roots_deduplicate_and_preserve_unread_paths() {
        let root = std::env::temp_dir().join(format!("scoria-agy-images-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("work")).unwrap();
        let picture = root.join("work/picture.png");
        let outside = root.join("outside.png");
        std::fs::write(&picture, b"fixture-picture").unwrap();
        std::fs::write(&outside, b"fixture-private").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, root.join("work/escape.png")).unwrap();
        let mut content = format!(
            "![made]({}) ![private]({}) ![escape]({})",
            picture.display(),
            outside.display(),
            root.join("work/escape.png").display()
        );
        let mut images = Vec::new();
        collect(
            &mut content,
            &mut images,
            Vec::new(),
            &root.join("work"),
            "../../..",
        )
        .unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0]["label"], "made");
        assert!(content.starts_with("made "));
        assert!(content.contains("![private]"));
        assert!(content.contains("![escape]"));
        let files = vec![(picture.clone(), String::new())];
        collect(
            &mut String::new(),
            &mut images,
            files,
            &root.join("work"),
            "id",
        )
        .unwrap();
        assert_eq!(images.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
