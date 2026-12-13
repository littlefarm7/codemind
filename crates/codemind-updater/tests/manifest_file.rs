//! Checks a manifest written by packaging/release/make-manifest.py and signed
//! by `codemind update sign` (paths given through env; skipped otherwise).

#[test]
fn signed_manifest_from_release_script() {
    let (Ok(file), Ok(pk)) = (std::env::var("CODEMIND_TEST_MANIFEST"), std::env::var("CODEMIND_TEST_PUBKEY")) else {
        return;
    };
    let bytes = std::fs::read(&file).unwrap();
    let sig = std::fs::read_to_string(format!("{file}.sig")).unwrap();
    codemind_updater::verify(&pk, &bytes, sig.trim()).expect("assinatura válida");
    let m: codemind_updater::Manifest = serde_json::from_slice(&bytes).unwrap();
    assert!(m.platforms.contains_key("linux-x86_64"));
    let mut tampered = bytes.clone();
    tampered[10] ^= 1;
    assert!(codemind_updater::verify(&pk, &tampered, sig.trim()).is_err());
}
