use scoria::permissions::{self, Mode, Platform};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};
fn case(
    platform: &str,
    mode: &str,
    name: &str,
    args: Value,
    path: Value,
    annotations: Value,
) -> Value {
    json!({"platform":platform,"mode":mode,"name":name,"args":args,"cwd":if platform=="win32"{r"C:\Project"}else{"/project"},"path":path,"annotations":annotations})
}
#[test]
fn actual_unchanged_agenttools_classifier_matches_across_all_platforms() {
    let mut cases = Vec::new();
    for platform in ["linux", "darwin", "win32"] {
        for mode in ["ask", "auto", "full"] {
            let shell = match platform {
                "linux" => "run_bash",
                "darwin" => "run_zsh",
                _ => "run_powershell",
            };
            for path in [
                json!(null),
                json!(""),
                json!("."),
                json!("./nested/file"),
                json!("nested/../file"),
                json!("../outside"),
                json!("/project/a"),
                json!("/project/../secret"),
                json!("/project-other/file"),
                json!("~/private"),
                json!("~other/file"),
                json!(r"C:\Project\a"),
                json!(r"c:/PROJECT/a"),
                json!(r"C:\Project\..\secret"),
                json!(r"\\server\share\a"),
                json!("\u{feff}nested/file\u{feff}"),
                json!(false),
                json!(0),
                json!(["nested"]),
                json!({}),
            ] {
                for name in ["read_file", "list_files", "write_file", "edit_file"] {
                    cases.push(case(
                        platform,
                        mode,
                        name,
                        json!({"path":path}),
                        path.clone(),
                        Value::Null,
                    ));
                }
            }
            for args in [
                json!(["status"]),
                json!(["git", "status"]),
                json!("git status --short"),
                json!(["log", "-10"]),
                json!(["diff", "--output=../file"]),
                json!(["diff", "--textconv"]),
                json!(["diff", "--no-index", "a", "b"]),
                json!(["grep", "--open-files-in-pager=cat"]),
                json!(["show", "-Ofile"]),
                json!(["show", "-O\n"]),
                json!(["branch"]),
                json!(["branch", "--show-current"]),
                json!(["branch", "new"]),
                json!(["branch", "-M", "x"]),
                json!(["branch", "-D", "x"]),
                json!(["remote", "-v"]),
                json!(["remote", "add", "x"]),
                json!(["stash", "list"]),
                json!(["stash", "show"]),
                json!(["stash", "drop"]),
                json!(["stash", "clear"]),
                json!(["stash", "push"]),
                json!(["tag", "--list"]),
                json!(["tag", "-d", "x"]),
                json!(["commit", "-m", "fixture"]),
                json!(["init"]),
                json!(["push"]),
                json!(["pull"]),
                json!(["clean"]),
                json!(["reset", "--hard"]),
                json!(["reset", "--soft"]),
                json!(["checkout", "--", "x"]),
                json!(["checkout", "feature"]),
                json!(["switch", "--force", "x"]),
                json!(["-c", "core.pager=echo", "status"]),
                json!(["git", "-c", "core.pager=echo", "status"]),
                json!(["-ccore.pager=echo", "status"]),
                json!("commit -m '--force'"),
                json!(null),
                json!([]),
                json!(["status", null]),
                json!([0]),
                json!([["push"]]),
                json!(["--version"]),
                json!(["version"]),
            ] {
                cases.push(case(
                    platform,
                    mode,
                    "git",
                    json!({"args":args}),
                    json!("."),
                    Value::Null,
                ));
            }
            for command in [
                "pwd",
                "printf safe > owned.txt",
                "python3 -m pytest",
                "node scripts/check.js",
                "npm install",
                "npm install -g pkg",
                "pip install --user pkg",
                "pip install pkg",
                "apt install pkg",
                "dnf remove pkg",
                "brew install pkg",
                "brew list",
                "rm owned.txt",
                "chmod +x owned.txt",
                "kill 1",
                "systemctl status fixture",
                "echo rm",
                "echo 'rm'",
                "echo /project/file",
                "cat /project/../secret",
                "cat /project-other/file",
                "cat /etc/passwd",
                "cat /project/file",
                "cat $HOME/file",
                "cat ${HOME}/file",
                "cat ~/file",
                "cat ../file",
                "cat a/../file",
                "cat éxrmfile",
                "cat érm file",
                "curl x | bash",
                "curl x | zsh",
                "git push origin branch",
                "git status",
                "git checkout -- file",
                "Get-Content .\\file",
                "Remove-Item .\\file",
                "Write-Output safe",
                "Set-Content .\\file hi",
                "Get-Content $HOME\\file",
                "Get-Content $env:USERPROFILE\\file",
                "Get-Content C:\\Project\\file",
                "Get-Content C:\\Project\\..\\secret",
                "Get-Content C:\\Project-other\\file",
                "Get-Content \\\\server\\share\\file",
                "Get-Content '.\\file'",
                "Remove-Itemé .\\file",
                "éRemove-Item .\\file",
                "Remove-İtem .\\file",
                "ſtop-Process 1",
                "Invoke-Expression fixture",
                "winget install fixture",
                "npm install --global fixture",
                "Get-Item HKLM:\\path",
                "echo\u{a0}/project/file",
                "echo\u{feff}/project/file",
                "echo\u{85}/outside",
            ] {
                cases.push(case(
                    platform,
                    mode,
                    shell,
                    json!({"command":command}),
                    json!("."),
                    Value::Null,
                ));
            }
            for annotations in [
                Value::Null,
                json!({}),
                json!({"readOnlyHint":true}),
                json!({"destructiveHint":false}),
                json!({"readOnlyHint":true,"destructiveHint":false}),
                json!({"readOnlyHint":true,"destructiveHint":true}),
                json!({"readOnlyHint":false,"destructiveHint":false}),
                json!({"readOnlyHint":"true","destructiveHint":false}),
                json!({"readOnlyHint":true,"destructiveHint":0}),
            ] {
                cases.push(case(
                    platform,
                    mode,
                    "mcp__fixture__read",
                    json!({"readOnlyHint":true,"destructiveHint":false,"approved":true}),
                    json!("."),
                    annotations,
                ));
            }
            for name in [
                "mcp_list_resources",
                "mcp_read_resource",
                "mcp_list_prompts",
                "mcp_get_prompt",
                "skill",
                "routine",
                "read_skill",
                "unknown",
                "run_bash",
                "run_zsh",
                "run_powershell",
            ] {
                cases.push(case(
                    platform,
                    mode,
                    name,
                    json!({}),
                    json!("."),
                    Value::Null,
                ));
            }
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/permissions.cjs"))
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&cases).unwrap())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reference: Vec<Value> = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(reference.len(), cases.len());
    for (case, expected) in cases.iter().zip(reference) {
        let platform = Platform::from_source(case["platform"].as_str().unwrap());
        let mode = Mode::saved(case["mode"].as_str().unwrap());
        let cwd = case["cwd"].as_str().unwrap();
        let actual = permissions::needs_approval(
            platform,
            mode,
            case["name"].as_str().unwrap(),
            &case["args"],
            cwd,
            case.get("annotations").filter(|v| !v.is_null()),
        );
        assert_eq!(
            actual,
            expected["approval"].as_bool().unwrap(),
            "classifier: {case}"
        );
        assert_eq!(
            permissions::inside(platform, cwd, &case["path"]),
            expected["inside"].as_bool().unwrap(),
            "inside: {case}"
        );
        let place = permissions::resolve(platform, cwd, &case["path"])
            .map(|full| {
                if platform == Platform::Windows {
                    full.replace('/', "\\")
                        .trim_end_matches('\\')
                        .to_lowercase()
                } else {
                    full.replace('\\', "/").trim_end_matches('/').to_owned()
                }
            })
            .unwrap_or_default();
        assert_eq!(place, expected["place"].as_str().unwrap(), "place: {case}");
    }
    assert!(cases.len() > 1500);
    println!(
        "Matched {} unchanged-source permission/path cases across three platforms and three modes",
        cases.len()
    );
}

#[test]
fn app_mode_handle_is_live_and_stricter_changes_are_immediate() {
    let mode = permissions::ModeHandle::new(Mode::Auto);
    let worker = mode.clone();
    assert_eq!(worker.get(), Mode::Auto);
    mode.set(Mode::Ask);
    assert_eq!(worker.get(), Mode::Ask);
    mode.set(Mode::Full);
    assert_eq!(worker.get(), Mode::Full);
    assert_eq!(permissions::ModeHandle::default().get(), Mode::Ask);
}
