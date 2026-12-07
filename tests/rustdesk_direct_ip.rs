use super::{AUTHORIZATION, verify};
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
fn requires_reading_back_the_exact_value() {
    assert!(verify("Y\n", "Y").is_ok());
    assert!(verify("N\r\n", "N").is_ok());
    for output in ["", "Y", "N extra", "Settings are disabled!"] {
        assert!(verify(output, "N").is_err());
    }
}

#[test]
fn distinguishes_missing_service_from_untrusted_installation() {
    assert!(verify("not-running", "Y").unwrap_err().to_string().contains("启动服务"));
    assert!(verify("untrusted", "Y").unwrap_err().to_string().contains("签名"));
}
