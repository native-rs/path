
// Isolated CI-only regression. Appended to the *unmodified* public Hub selector in its
// own disposable checkout; never compiled into Path or shipped in Hub.
#[cfg(test)]
mod path_sdk_release_gate {
    use super::{select, Channel, Target};
    use serde_json::{json, Value};
    #[test]
    fn current_and_fresh_path_select_the_exact_packaged_successor() {
        let env = |k| std::env::var(k).unwrap();
        let version = env("PATH_RC_VERSION");
        let previous = env("PATH_BASELINE_VERSION");
        let digest = env("PATH_RC_SHA256");
        let filename = format!("Path-Rebuilt-Preview-Setup-{version}.exe");
        let size: u64 = env("PATH_RC_SIZE").parse().unwrap();
        let old: Value = serde_json::from_slice(&std::fs::read(env("PATH_PUBLIC_OLD")).unwrap()).unwrap();
        let companions: Value = serde_json::from_slice(&std::fs::read(env("PATH_PUBLIC_TRIO")).unwrap()).unwrap();
        let rc = json!({"tag_name": format!("v{version}"), "prerelease":false, "draft":false, "assets":[
            {"id": 901, "name":filename, "state":"uploaded", "size":size, "digest":format!("sha256:{digest}")},
            {"id": 902, "name":format!("{filename}.sha256"), "state":"uploaded", "size":100,"digest":null}
        ]});
        assert_eq!(old["tag_name"], format!("v{previous}"));
        assert_eq!(companions["tag_name"], "light-v0.3.7");
        let rows = [companions.clone(), rc.clone(), old.clone()];
        let check = |from: &str, rows: &[Value]| {
            let chan = if from == "0.0.0" { Channel::for_fresh_install("native.path") } else { Channel::for_installed_path(true) };
            let target = Target {id:"native.path".into(), version:from.into(), channel:chan};
            select(&target, serde_json::to_vec(rows).unwrap().as_slice())
        };
        for from in [previous.as_str(),"0.0.0"] {
            let offer = check(from, &rows).unwrap().unwrap();
            assert_eq!((offer.version,offer.name,offer.sha256,offer.size), (version.clone(),filename.clone(),digest.clone(),size));
            assert!(!offer.migration);
            assert_eq!(offer.fresh, from == "0.0.0");
        }
        assert!(check(&version, &rows).unwrap().is_none());
        let mut broken = rc; broken["assets"][0]["digest"] = Value::Null;
        assert!(check(&previous, &[old, broken, companions]).is_err(), "A checksum sidecar is not a trusted asset digest");
        println!("Shipping Hub selects full {filename} from fresh or installed {previous}, never re-offers {version}; refuses missing digest even with SHA sidecar.");
    }
}
