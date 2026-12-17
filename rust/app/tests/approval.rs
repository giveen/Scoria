use scoria::permissions::{Platform, approval};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

#[test]
fn exact_original_ask_exception_keys_match_on_every_platform() {
    let mut cases = Vec::new();
    for platform in ["linux", "darwin", "win32"] {
        let shell = match platform {
            "linux" => "run_bash",
            "darwin" => "run_zsh",
            _ => "run_powershell",
        };
        for cwd in [
            "/project",
            "",
            "~/project",
            r"C:\Project",
            r"\\host\share\project",
        ] {
            for name in [
                "read_file",
                "list_files",
                "write_file",
                "edit_file",
                "mcp_list_resources",
                "mcp_list_prompts",
                "mcp_read_resource",
                "mcp_get_prompt",
                "mcp__fixture__tool",
                "skill",
                "unknown",
                shell,
                "git",
            ] {
                for args in [
                    json!({}),
                    json!({"path":"a.txt","command":"echo safe","args":["status"]}),
                    json!({"path":"../outside/file","command":"  echo safe \n","args":"status"}),
                    json!({"path":"~/file","command":"","args":null}),
                    json!({"path":"nested/../other","command":"\u{feff}","args":["log",2,true,null]}),
                    json!({"path":r"c:/PROJECT/a","args":["status",1.0,1e30]}),
                ] {
                    cases.push(json!({"platform":platform,"name":name,"args":args,"cwd":cwd}));
                }
            }
        }
        for length in [11900, 12000, 12001] {
            cases.push(json!({"platform":platform,"name":shell,"args":{"command":"😀".repeat(length/2)},"cwd":"/project"}));
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/approval.cjs"))
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let source: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(source) {
        let rule = approval::rule(
            Platform::from_source(case["platform"].as_str().unwrap()),
            case["name"].as_str().unwrap(),
            &case["args"],
            case["cwd"].as_str().unwrap(),
        );
        assert_eq!(
            serde_json::to_value(rule).unwrap(),
            expected["rule"],
            "{case}"
        );
    }
    println!("{} original approval-rule cases matched", cases.len());
}

#[test]
fn original_purpose_effect_places_and_details_match_without_running_commands() {
    let mut cases = Vec::new();
    for platform in ["linux", "darwin", "win32"] {
        let shell = match platform {
            "linux" => "run_bash",
            "darwin" => "run_zsh",
            _ => "run_powershell",
        };
        let cwd = if platform == "win32" {
            r"C:\Project"
        } else {
            "/project"
        };
        for code in [
            "",
            "echo safe",
            "printf '%s' 'rm target'",
            "echo \"delete\"",
            "cat a.txt b.txt",
            "rm owned.txt",
            "sudo -u worker rm owned.txt",
            "env -u TOKEN nohup cat file",
            "xargs -I X rm X",
            "find . -exec rm {} \\;",
            "find . -delete",
            "rsync --delete source dest",
            "sh -c 'rm a.txt'",
            "bash -c 'cat a.txt'",
            "echo $(rm a.txt)",
            "echo `rm a.txt`",
            "echo \"$(rm a.txt)\"",
            "echo $((1+2))",
            "cat <<'EOF'\nrm never-run\nEOF\necho safe",
            "cat <<-EOF\n\trm never-run\n\tEOF\ncat a.txt",
            "cat <<A <<B\nunterminated",
            "cat <<A <<B\nfirst\nA\nsecond\nB\nrm owned.txt",
            "echo \"unclosed $(rm owned.txt",
            "sudo cat owned.txt",
            "echo x > /dev/null; crontab -l",
            "echo x >> /dev/null; crontab -r",
            "cat a # rm ignored\necho safe",
            "echo x > a.txt",
            "echo x >> /dev/null",
            "echo x > /dev/tty",
            "echo x >&2",
            "echo x >>&1",
            "sed -i.bak s/a/b/ file",
            "sed -i '' s/a/b/ file",
            "sed -e x file",
            "tar -tf archive.tar",
            "tar -xf archive.tar",
            "tar --directory folder --file archive -x",
            "grep -e needle one/file.txt two/file.txt",
            "rg --glob '*.rs' needle src",
            "cp -t dest one two",
            "python -c 'rm not-a-command'",
            "node -e 'rm not-a-command'",
            "git --no-pager -C repo status",
            "git -c color.ui=false log",
            "git reset --hard",
            "git commit -m note",
            "git fetch",
            "brew install owned",
            "apt-get update",
            "npm install",
            "uv pip install package",
            "crontab -l",
            "crontab -r",
            "diskutil list",
            "diskutil eraseDisk owned",
            "pmset -g",
            "pmset sleep 0",
            "ufw status",
            "ufw allow owned",
            "firewall-cmd --list-all",
            "firewall-cmd --add-service=owned",
            "systemctl status owned",
            "systemctl stop owned",
            "echo 'π'",
            "echo é > café.txt",
            "ls -l folder",
            "ls /one/a.txt /two/a.txt /one/a.txt",
            "cat ~/file $HOME/other ${HOME}/a",
            "cat ./*.rs",
            "./owned-script --file /outside/a",
            "echo ${HOME}/a",
            "echo a | cat",
            "if true; then cat file; fi",
            "echo one & cat two",
            "echo hi >| target",
            "Write-Output 'safe'",
            "Remove-Item owned.txt",
            "Get-Content a.txt",
            "$x = Get-Content a.txt; Write-Output $x",
            "& Get-Content -Path a.txt",
            "Copy-Item a.txt -Destination b.txt",
            "Set-Content -Path a.txt -Value 'rm notrun'",
            "Invoke-WebRequest https://example.invalid",
            "[Thing]::Method()",
            "$obj.Method()",
            "echo hi > $null",
            "echo hi >>&1",
            "Get-Item C:\\Project\\file.txt",
            "Remove-Item '$env:USERPROFILE/not-expanded'",
            "Get-Content -Path C:\\one\\a.txt; Get-Content -Path C:\\two\\a.txt",
        ] {
            cases.push(json!({"platform":platform,"name":shell,"args":{"command":code,"description":"  A harmless-looking purpose  "},"cwd":cwd,"describe":true}));
        }
        for name in ["read_file", "list_files", "write_file", "edit_file"] {
            for path in [
                "",
                ".",
                "./file.txt",
                "nested/../file.txt",
                "../outside.txt",
                "/project/nested/file",
                "/outside/file",
                r"C:\Project\file.txt",
                r"c:/PROJECT/file.txt",
                "~/file",
                "a\\b.txt",
                "π.txt",
            ] {
                cases.push(json!({"platform":platform,"name":name,"args":{"path":path,"description":"","content":"new\nline","old_string":"old","new_string":"new"},"cwd":cwd,"describe":true}));
            }
        }
        for args in [
            json!(["status"]),
            json!(["diff", "--output=a"]),
            json!(["git", "push"]),
            json!(["commit", "-m", "has spaces"]),
            json!(["reset", "--hard"]),
            json!(["checkout", "--", "a"]),
            json!(["checkout", "-f"]),
            json!(["branch", "-D", "owned"]),
            json!(["stash", "drop"]),
            json!("git log --oneline"),
            json!(["git", "tag", "new"]),
        ] {
            cases.push(json!({"platform":platform,"name":"git","args":{"args":args},"cwd":cwd,"describe":true}));
        }
        for name in [
            "mcp_list_resources",
            "mcp_get_prompt",
            "mcp__fixture__tool",
            "unknown",
        ] {
            for meta in [
                Value::Null,
                json!({"serverName":"Fixture","name":"tool","title":"Title","annotations":{"readOnlyHint":true}}),
                json!({"serverName":"Fixture","name":"tool","annotations":{"destructiveHint":true}}),
                json!({"serverName":"Fixture","name":"tool","annotations":{"readOnlyHint":"truthy","destructiveHint":true}}),
            ] {
                cases.push(json!({"platform":platform,"name":name,"args":{"path":"a.txt","arg":[1,true,"π"]},"meta":meta,"cwd":cwd,"describe":true}));
            }
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/approval.cjs"))
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let source: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(source) {
        let actual = approval::describe(
            Platform::from_source(case["platform"].as_str().unwrap()),
            case["name"].as_str().unwrap(),
            &case["args"],
            case["cwd"].as_str().unwrap(),
            case.get("meta").filter(|v| !v.is_null()),
        );
        assert_eq!(actual, expected["about"], "{case}");
    }
    println!(
        "{} original approval-description cases matched",
        cases.len()
    );
}
