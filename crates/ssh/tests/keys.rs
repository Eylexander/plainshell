//! Reads keys made by the real `ssh-keygen`, so no private key is ever committed.

use std::{fs, process::Command};

use plainshell_ssh::keys::{KeyError, KeyInfo, create, fingerprint, inspect, public};

struct Generated {
    private: String,
    public: String,
    fingerprint: String,
}

fn generate(args: &[&str], passphrase: &str) -> Generated {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let output = Command::new("ssh-keygen")
        .args(["-q", "-C", "test", "-N", passphrase, "-f"])
        .arg(&path)
        .args(args)
        .output()
        .expect("ssh-keygen is installed");
    assert!(output.status.success(), "{output:?}");

    let public_path = path.with_extension("pub");
    let listed = Command::new("ssh-keygen")
        .arg("-lf")
        .arg(&public_path)
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    Generated {
        private: fs::read_to_string(&path).unwrap(),
        public: fs::read_to_string(public_path).unwrap(),
        fingerprint: listed.split_whitespace().nth(1).unwrap().into(),
    }
}

fn ed25519(passphrase: &str) -> Generated {
    generate(&["-t", "ed25519"], passphrase)
}

#[test]
fn reads_every_common_format() {
    let ecdsa = ["-t", "ecdsa", "-b", "256"];
    let rsa = ["-t", "rsa", "-b", "2048"];
    let cases: [(&[&str], &[&str], &str); 6] = [
        (&["-t", "ed25519"], &[], "ssh-ed25519"),
        (&ecdsa, &[], "ecdsa-sha2-nistp256"),
        (&ecdsa, &["-m", "PKCS8"], "ecdsa-sha2-nistp256"),
        (&rsa, &[], "ssh-rsa"),
        (&rsa, &["-m", "PEM"], "ssh-rsa"),
        (&rsa, &["-m", "PKCS8"], "ssh-rsa"),
    ];
    for (kind, format, algorithm) in cases {
        for passphrase in ["", "open sesame"] {
            let args = [kind, format].concat();
            let key = generate(&args, passphrase);
            // In this format a Mac describes the curve in full instead of naming it, which makes
            // the key much longer. The library cannot read that.
            if cfg!(target_os = "macos") && kind == ecdsa && format == ["-m", "PKCS8"] {
                assert!(key.private.len() > 500, "{}", key.private.len());
                let result = inspect(&key.private, Some(passphrase));
                assert_eq!(result, Err(KeyError::NotAPrivateKey), "now it can");
                continue;
            }
            let expected = KeyInfo {
                algorithm: algorithm.into(),
                fingerprint: key.fingerprint,
            };
            assert_eq!(
                inspect(&key.private, Some(passphrase)),
                Ok(expected),
                "{args:?} with passphrase {passphrase:?}"
            );
        }
    }
}

#[test]
fn encrypted_key_asks_for_its_passphrase() {
    let key = ed25519("open sesame");
    assert_eq!(inspect(&key.private, None), Err(KeyError::NeedsPassphrase));
    assert_eq!(
        inspect(&key.private, Some("")),
        Err(KeyError::NeedsPassphrase)
    );
    assert_eq!(
        inspect(&key.private, Some("wrong")),
        Err(KeyError::WrongPassphrase)
    );
}

#[test]
fn outdated_encryption_is_not_blamed_on_the_passphrase() {
    let args = ["-t", "ecdsa", "-b", "256", "-m", "PEM"];
    let encrypted = generate(&args, "open sesame");
    assert_eq!(
        inspect(&encrypted.private, Some("open sesame")),
        Err(KeyError::OutdatedEncryption)
    );
    let plain = generate(&args, "");
    assert_eq!(
        inspect(&plain.private, None).unwrap().fingerprint,
        plain.fingerprint
    );
}

#[test]
fn a_damaged_key_is_not_blamed_on_the_passphrase() {
    let key = generate(&["-t", "rsa", "-b", "2048", "-m", "PKCS8"], "open sesame");
    let mut lines: Vec<_> = key.private.lines().collect();
    assert_eq!(lines[0], "-----BEGIN ENCRYPTED PRIVATE KEY-----");
    lines.remove(lines.len() / 2);
    assert_eq!(
        inspect(&lines.join("\n"), Some("open sesame")),
        Err(KeyError::NotAPrivateKey)
    );
    assert_eq!(
        inspect(&key.private, Some("wrong")),
        Err(KeyError::WrongPassphrase)
    );
}

#[test]
fn unneeded_passphrase_is_ignored() {
    assert!(inspect(&ed25519("").private, Some("not needed")).is_ok());
}

#[test]
fn tolerates_pasted_whitespace() {
    let key = ed25519("");
    let pasted = format!("\r\n  {}\r\n\r\n", key.private.replace('\n', " \r\n  "));
    assert_eq!(inspect(&pasted, None).unwrap().fingerprint, key.fingerprint);
}

#[test]
fn rejects_anything_else() {
    let key = ed25519("");
    let half = &key.private[..key.private.len() / 2];
    for text in ["", "hello", key.public.as_str(), half] {
        assert_eq!(inspect(text, None), Err(KeyError::NotAPrivateKey), "{text}");
    }
}

#[test]
fn a_locked_key_from_openssh_still_tells_which_one_it_is() {
    for passphrase in ["", "secret"] {
        let key = ed25519(passphrase);
        assert_eq!(fingerprint(&key.private), Some(key.fingerprint));
    }
    assert_eq!(fingerprint("nothing"), None);
}

#[test]
fn a_created_key_is_one_that_ssh_keygen_reads() {
    let private = create().unwrap();
    assert_eq!(inspect(&private, None).unwrap().algorithm, "ssh-ed25519");
    assert_ne!(*private, *create().unwrap());

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key.pub");
    fs::write(&path, public(&private, None, "my key").unwrap()).unwrap();
    let listed = Command::new("ssh-keygen").arg("-lf").arg(&path).output();
    let listed = String::from_utf8(listed.unwrap().stdout).unwrap();
    let expected = inspect(&private, None).unwrap().fingerprint;
    assert!(listed.contains(&expected), "{listed}");
    assert!(listed.contains("my key"), "{listed}");
}

#[test]
fn the_public_half_is_the_one_from_ssh_keygen() {
    for (kind, passphrase) in [("ed25519", ""), ("ed25519", "secret"), ("rsa", "")] {
        let key = generate(&["-t", kind], passphrase);
        let shown = public(&key.private, Some(passphrase), "test").unwrap();
        assert_eq!(shown, key.public.trim());
    }
    let key = generate(&["-t", "ed25519"], "secret");
    let wrong = public(&key.private, Some("other"), "test");
    assert_eq!(wrong.unwrap_err(), KeyError::WrongPassphrase);
}

#[test]
fn a_name_cannot_add_lines_to_the_public_half() {
    let key = generate(&["-t", "ed25519"], "");
    let shown = public(&key.private, None, " a\nssh-ed25519 b\r ").unwrap();
    assert_eq!(shown.lines().count(), 1);
    assert!(shown.ends_with(" a ssh-ed25519 b"), "{shown}");
}
