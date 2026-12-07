use super::{AUTHORIZATION, read_state};
use std::process::Command;

#[test]
fn authorization_passes_shell_arguments_as_data() {
    let script = AUTHORIZATION.replace(" with administrator privileges", "");
    let value = "path 'quoted'; $(echo wrong)";
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &script, "--", "printf '%s' \"$1\"", "test", value])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim_end(), value);
}

#[test]
fn requires_an_explicit_state_from_the_authorized_command() {
    assert!(read_state("Y\n").unwrap());
    assert!(!read_state("N\r\n").unwrap());
    for output in ["", "N extra", "Settings are disabled!"] {
        assert!(read_state(output).is_err());
    }
}

#[test]
fn distinguishes_missing_service_from_untrusted_installation() {
    assert!(read_state("not-running").unwrap_err().to_string().contains("启动服务"));
    assert!(read_state("untrusted").unwrap_err().to_string().contains("签名"));
}
