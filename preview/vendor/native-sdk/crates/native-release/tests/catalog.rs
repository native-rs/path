use ed25519_dalek::{Signer, SigningKey};
use native_release::{ArtifactKind, Channel, Error, VerifiedCatalog, WindowsTarget};
use serde_json::json;
use sha2::{Digest, Sha256};

#[test]
fn verified_catalog_selects_only_a_new_compatible_release_and_verifies_bytes() {
    let installer = b"setup contents";
    let bytes = serde_json::to_vec(&json!({
        "schema_version": 1,
        "issued_at": 100,
        "expires_at": 200,
        "releases": [{
            "app_id": "native.path",
            "version": "0.2.0",
            "channel": "stable",
            "architecture": "x64",
            "minimum_build": 22631,
            "url": "https://github.com/native-rs/path-releases/releases/download/v0.2.0/Path.exe",
            "size": installer.len(),
            "sha256": format!("{:x}", Sha256::digest(installer)),
            "publisher": "native.",
            "notes": "https://github.com/native-rs/path-releases/releases/tag/v0.2.0"
        }]
    }))
    .unwrap();
    let key = SigningKey::from_bytes(&[11; 32]);
    let signature = key.sign(&bytes).to_bytes();
    let public = key.verifying_key().to_bytes();
    let catalog = VerifiedCatalog::parse(&bytes, &signature, &public, 150).unwrap();
    let target = WindowsTarget::x64(26100);
    let release = catalog
        .update(
            "native.path",
            &"0.1.0".parse().unwrap(),
            Channel::Stable,
            target,
            150,
        )
        .unwrap()
        .unwrap();
    release.verify_bytes(&installer[..]).unwrap();
    assert!(release.verify_bytes(&b"bad contents!!"[..]).is_err());
    assert!(
        catalog
            .update(
                "native.path",
                &"0.2.0".parse().unwrap(),
                Channel::Stable,
                target,
                150
            )
            .unwrap()
            .is_none()
    );
    assert!(
        catalog
            .update(
                "native.path",
                &"0.1.0".parse().unwrap(),
                Channel::Stable,
                WindowsTarget::x64(22000),
                150
            )
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        catalog.update(
            "native.path",
            &"0.1.0".parse().unwrap(),
            Channel::Stable,
            target,
            201
        ),
        Err(Error::Expired)
    ));
    let [mut wrong, ..] = signature;
    wrong ^= 1;
    let mut altered = signature;
    altered[0] = wrong;
    assert!(matches!(
        VerifiedCatalog::parse(&bytes, &altered, &public, 150),
        Err(Error::Signature)
    ));
}

#[test]
fn setup_and_msi_can_share_one_release_version_without_ambiguous_selection() {
    let key = SigningKey::from_bytes(&[13; 32]);
    let artifact = |kind, file| {
        json!({
            "app_id": "native.srez",
            "version": "0.2.0",
            "channel": "stable",
            "architecture": "x64",
            "minimum_build": 22631,
            "kind": kind,
            "url": format!("https://example.com/v0.2.0/{file}"),
            "size": 1,
            "sha256": "a".repeat(64),
            "publisher": "native.",
            "notes": "https://example.com/v0.2.0"
        })
    };
    let encoded = serde_json::to_vec(&json!({
        "schema_version": 1, "issued_at": 100, "expires_at": 200,
        "releases": [artifact("msi", "Srez.msi"), artifact("setup_exe", "Srez.exe")]
    }))
    .unwrap();
    let catalog = VerifiedCatalog::parse(
        &encoded,
        &key.sign(&encoded).to_bytes(),
        &key.verifying_key().to_bytes(),
        150,
    )
    .unwrap();
    let current = "0.1.0".parse().unwrap();
    let target = WindowsTarget::x64(26100);
    let default = catalog
        .update("native.srez", &current, Channel::Stable, target, 150)
        .unwrap()
        .unwrap();
    let msi = catalog
        .update_for_kind(
            "native.srez",
            &current,
            Channel::Stable,
            target,
            ArtifactKind::Msi,
            150,
        )
        .unwrap()
        .unwrap();
    assert_eq!(default.kind(), ArtifactKind::SetupExe);
    assert_eq!(msi.kind(), ArtifactKind::Msi);
    assert!(msi.url().ends_with(".msi"));
    assert_eq!(msi.version(), default.version());
    assert_eq!(msi.app_id().as_str(), "native.srez");
}
