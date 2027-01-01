//! What is typed into a shell, and what it answers.

use std::process::Output;

pub fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Each line is for the shell. After `=>` stands what it prints, in parts with
/// `&` between them: `=` is all of it, and `~` is not in it. With `!`, it
/// fails and says this on the error output.
pub fn talk(shell: impl Fn(&str) -> Output, lines: &str) {
    for line in lines.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (script, wants) = line.rsplit_once("=>").unwrap_or((line, ""));
        let out = shell(script);
        let (wants, text) = match wants.trim().strip_prefix('!') {
            Some(wants) => {
                assert_eq!(out.status.code(), Some(1), "{line}");
                assert!(!out.stderr.is_empty(), "{line}");
                (wants, said(&out))
            }
            None => {
                assert!(out.status.success(), "{line}\n{}", said(&out));
                (wants.trim(), String::from_utf8(out.stdout).unwrap())
            }
        };
        for want in wants.split(" & ").map(str::trim) {
            let right = match want.as_bytes().first() {
                Some(b'=') => text.trim_end() == &want[1..],
                Some(b'~') => !text.contains(&want[1..]),
                _ => text.contains(want),
            };
            assert!(right, "{line}\n{text}");
        }
    }
}
