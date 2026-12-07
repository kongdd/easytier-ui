use super::*;

#[test]
fn apple_script_preserves_arguments_as_data() {
    let value = "路径 'quoted'; $(echo wrong)";
    let script = SCRIPT.replace(" with administrator privileges", "");
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", &script, "--", "/usr/bin/printf", "%s", value])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim_end(), value);
}
