#[path="scan.rs"] mod scan;
use std::{path::PathBuf, sync::atomic::AtomicBool};
fn main() {
    let a: Vec<_> = std::env::args_os().collect();
    let root = PathBuf::from(&a[1]);
    let expected = root.join("zz-last").join("ОтЧёТ.txt");
    let distinct = root.join("zz-last").join("unique.long");
    let stop = AtomicBool::new(false);
    let when = std::time::Instant::now();
    let r = scan::walk(&root,Some("  ОТЧЁТ.TXT "),&stop,|_,_|{}).unwrap();
    let exact = r.rows.iter().any(|row| row.path == expected);
    let first = &r.rows[0].path;
    println!("files={} total_matches={} displayed={} exact_in_display={} exact_first={} elapsed_us={}",r.files,r.matches,r.rows.len(),exact,first == &expected,when.elapsed().as_micros());
    assert_eq!((r.matches,r.rows.len()),(5010,5000));
    if a[2] == "candidate" {
        assert_eq!(first,&expected);
        let mut wanted:Vec<_>=(0..5009).map(|i| root.join(format!("p{i:05}-отчёт.txt.bak"))).collect();
        wanted.sort();
        assert_eq!(r.rows[1..].iter().map(|r|&r.path).collect::<Vec<_>>(),wanted[..4999].iter().collect::<Vec<_>>());
    } else { assert_ne!(first,&expected,"control should expose the ordering defect"); }
    let one=scan::walk(&root,Some("UNIQUE"),&stop,|_,_|{}).unwrap();
    assert_eq!((one.matches,one.rows[0].path.as_path(),one.rows[0].bytes),(1,distinct.as_path(),7));
    let disk=scan::walk(&root,None,&stop,|_,_|{}).unwrap();
    assert_eq!((disk.total,disk.files),(11,5011));
    let cancel=AtomicBool::new(true);
    assert_eq!(scan::walk(&root,Some("отчёт"),&cancel,|_,_|{}).err().unwrap().kind(),std::io::ErrorKind::Interrupted);
}