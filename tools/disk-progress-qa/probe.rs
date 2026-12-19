#[path="base-scan.rs"] mod baseline;
#[path="scan.rs"] mod candidate;
use std::{path::{Path,PathBuf}, time::Instant,sync::atomic::{AtomicBool, Ordering}};
fn main() {
    let a:Vec<_>=std::env::args_os().collect();
    let root=PathBuf::from(&a[1]); assert!(!root.exists());
    std::fs::create_dir(&root).unwrap();
    let kids:Vec<_>=["00-part","10-part","zz-part"].into_iter().map(|n|root.join(n)).collect();
    for dir in &kids {std::fs::create_dir(dir).unwrap();}
    let natural:Vec<_>=std::fs::read_dir(&root).unwrap().map(|e|e.unwrap().path()).collect();
    for (n,kid) in natural.iter().enumerate() {
        if n<2 { std::fs::write(kid.join("ок.txt"),[0u8;13]).unwrap(); } else {
            for i in 0..8192 {
                let sub=kid.join(format!("d{i:05}")); std::fs::create_dir(&sub).unwrap();
                std::fs::write(sub.join("leaf"),[0u8;17]).unwrap();
            }
        }
    }
    let stop=AtomicBool::new(false);
    let mut baseline_rows=Vec::new();
    let mut bt=Vec::new(); let mut ct=Vec::new();let mut ft=Vec::new();
    for old in [true,false,false,true,true,false,false,true] {
        let t=Instant::now();
        if old {
            let r=baseline::walk(&root,None,&stop,|_,_|{}).unwrap();
            let elapsed=t.elapsed().as_micros();
            assert_eq!((r.total,r.files,r.skipped),(26+8192*17,8194,0));
            let out:Vec<_>=r.rows.into_iter().map(|r|(r.path,r.bytes,r.folder)).collect();
            if baseline_rows.is_empty(){baseline_rows=out;} else {assert_eq!(baseline_rows,out);}
            bt.push(elapsed);println!("baseline first_available_us={elapsed} final_us={elapsed}");
        } else {
            let mut first=None; let mut rows=Vec::new();
            let r=candidate::walk_stream(&root,None,&stop,|seen,_,row|{
                if let Some(row)=row {
                    first.get_or_insert_with(||(t.elapsed().as_micros(),seen));
                    rows.push((row.path.clone(),row.bytes,row.folder));
                }
            }).unwrap();let elapsed=t.elapsed().as_micros();let (first,seen)=first.unwrap();
            assert_eq!((r.total,r.files,r.skipped),(26+8192*17,8194,0));
            let out:Vec<_>=r.rows.into_iter().map(|r|(r.path,r.bytes,r.folder)).collect();
            assert_eq!(out,baseline_rows);
            assert_eq!(rows.len(),3);assert_eq!(rows[0].1,13);assert!(seen<6);assert!(first<elapsed);
            rows.sort();let mut sorted=out;sorted.sort();assert_eq!(rows,sorted);
            ft.push(first);ct.push(elapsed);println!("candidate first_available_us={first} seen={seen} final_us={elapsed}");
        }
    }
    let mut emitted=0;
    let cancelled=candidate::walk_stream(&root,None,&stop,|_,_,row|{
        if row.is_some(){emitted+=1;stop.store(true,Ordering::Relaxed);}
    });
    assert!(matches!(cancelled,Err(e) if e.kind()==std::io::ErrorKind::Interrupted));
    assert_eq!(emitted,1);stop.store(false,Ordering::Relaxed);
    let route=root.join(natural[0].file_name().unwrap());let mut observed=Vec::new();
    candidate::walk_stream(&route,None,&stop,|_,_,r|if let Some(r)=r{observed.push(r.path.clone());}).unwrap();
    assert_eq!(observed,vec![route.join(Path::new("ок.txt"))]);
    fn med(v:&mut [u128])->u128{v.sort();(v[1]+v[2])/2}
    println!("DISK_RESULT base_final_us={} candidate_final_us={} candidate_first_child_us={} finals_identical=true cancel_route=true",med(&mut bt),med(&mut ct),med(&mut ft));
}