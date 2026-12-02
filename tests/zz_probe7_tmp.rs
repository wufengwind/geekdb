#[path = "v1_storage_acceptance.rs"]
mod acc;

use geekdb::v1::{Config, Database};
use std::fs;
use std::path::PathBuf;

#[test]
fn who_writes_after_meta_corruption() {
    let dir = PathBuf::from("/tmp/r04_meta_probe");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    {
        let db = Database::open(&dir).unwrap();
        let mut s = db.session().unwrap();
        s.execute("CREATE TABLE P (id BIGINT PRIMARY KEY)").unwrap();
        for i in 1..=20 {
            s.execute(&format!("INSERT INTO P VALUES ({i})")).unwrap();
        }
        db.checkpoint().unwrap();
    }
    let path = dir.join("data.gdb");
    let before = fs::read(&path).unwrap();
    let mut after = before.clone();
    after[5] ^= 0x40;
    fs::write(&path, &after).unwrap();
    let cfg = Config { buffer_pool_bytes: 8 * 1024 * 1024, ..Default::default() };
    let res = Database::open_with_config(&dir, cfg);
    println!("EVIDENCE open err = {:?}", res.err().map(|e| format!("{e}")));
    let now = fs::read(&path).unwrap();
    println!("EVIDENCE len before={} after={}", before.len(), now.len());
    let diffs: Vec<(usize, u8, u8)> = before.iter().zip(now.iter()).enumerate()
        .filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, *a, *b)).collect();
    println!("EVIDENCE diffs count={} first={:?}", diffs.len(), &diffs[..diffs.len().min(12)]);
    for entry in fs::read_dir(&dir).unwrap() {
        println!("EVIDENCE entry {:?}", entry.unwrap().path());
    }
}
