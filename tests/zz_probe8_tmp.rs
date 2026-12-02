use geekdb::v1::{Config, Database};
use std::fs;
use std::path::PathBuf;

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}
fn payload(seed: u64, id: u64, len: usize) -> String {
    const AB: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut st = seed ^ id.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        out.push(AB[((st >> 33) as usize) % AB.len()] as char);
    }
    out
}

#[test]
fn meta_corruption_with_live_wal() {
    let dir = PathBuf::from("/tmp/r04_probe8");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cfg = || Config {
        buffer_pool_bytes: 8 * 1024 * 1024,
        lock_timeout: std::time::Duration::from_millis(5000),
        wal_segment_bytes: 4 * 1024 * 1024,
        wal_checkpoint_threshold_bytes: 0,
    };
    {
        let db = Database::open_with_config(&dir, cfg()).unwrap();
        let mut s = db.session().unwrap();
        s.execute("CREATE TABLE C4 (id BIGINT PRIMARY KEY, payload TEXT)").unwrap();
        for round in 0..6u64 {
            s.begin().unwrap();
            for i in 0..40u64 {
                let id = round * 40 + i + 1;
                s.execute(&format!("INSERT INTO C4 VALUES ({}, {})", id, q(&payload(20, id, 700)))).unwrap();
            }
            s.commit().unwrap();
        }
        println!("EVIDENCE rows = {:?}", s.execute("SELECT COUNT(*) FROM C4").unwrap().rows);
    }
    let path = dir.join("data.gdb");
    let before = fs::read(&path).unwrap();
    let wal_before: Vec<(String, u64)> = fs::read_dir(dir.join("wal")).unwrap()
        .map(|e| { let p = e.unwrap().path(); (p.file_name().unwrap().to_string_lossy().into_owned(), fs::metadata(&p).unwrap().len()) })
        .collect();
    let mut after = before.clone();
    after[5] ^= 0x40;
    fs::write(&path, &after).unwrap();
    let res = Database::open_with_config(&dir, Config { buffer_pool_bytes: 8 * 1024 * 1024, ..Default::default() });
    println!("EVIDENCE open -> {:?}", res.err().map(|e| format!("{e}")));
    let now = fs::read(&path).unwrap();
    let diffs: Vec<(usize, u8, u8)> = before.iter().zip(now.iter()).enumerate()
        .filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, *a, *b)).collect();
    println!("EVIDENCE data.gdb len {} -> {}, diffs={} first={:?}", before.len(), now.len(), diffs.len(), &diffs[..diffs.len().min(8)]);
    let wal_after: Vec<(String, u64)> = fs::read_dir(dir.join("wal")).unwrap()
        .map(|e| { let p = e.unwrap().path(); (p.file_name().unwrap().to_string_lossy().into_owned(), fs::metadata(&p).unwrap().len()) })
        .collect();
    println!("EVIDENCE wal before {wal_before:?} after {wal_after:?}");
}
