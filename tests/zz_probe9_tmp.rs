use geekdb::v1::{Config, Database};
use std::fs;
use std::path::PathBuf;

#[test]
fn keyset_pages_read_probe() {
    let dir = PathBuf::from("/tmp/keyset_probe");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let db = Database::open_with_config(&dir, Config { buffer_pool_bytes: 8 * 1024 * 1024, ..Default::default() }).unwrap();
    let mut s = db.session().unwrap();
    s.execute("CREATE TABLE K (id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)").unwrap();
    for round in 0..20u64 {
        s.begin().unwrap();
        for i in 0..200u64 {
            let id = round * 200 + i + 1;
            let payload: String = std::iter::repeat('x').take(1500).collect();
            s.execute(&format!("INSERT INTO K VALUES ({id}, {}, '{payload}')", id % 977)).unwrap();
        }
        s.commit().unwrap();
    }
    db.checkpoint().unwrap();
    let full = s.execute("SELECT COUNT(*) FROM K").unwrap();
    println!("EVIDENCE full-scan stats {:?}", full.stats);
    println!("EVIDENCE explain keyset:\n{}", s.execute("EXPLAIN SELECT id, payload FROM K WHERE id > 1000 ORDER BY id LIMIT 200").unwrap().explain.unwrap());
    let o = s.execute("SELECT id, payload FROM K WHERE id > 1000 ORDER BY id LIMIT 200").unwrap();
    println!("EVIDENCE keyset stats {:?} rows={}", o.stats, o.rows.len());
    println!("EVIDENCE explain no-limit range:\n{}", s.execute("EXPLAIN SELECT id FROM K WHERE id > 1000 ORDER BY id").unwrap().explain.unwrap());
    let o2 = s.execute("SELECT id FROM K WHERE id > 1000 ORDER BY id").unwrap();
    println!("EVIDENCE range stats {:?} rows={}", o2.stats, o2.rows.len());
    println!("EVIDENCE explain point:\n{}", s.execute("EXPLAIN SELECT payload FROM K WHERE id = 1500").unwrap().explain.unwrap());
    let o3 = s.execute("SELECT payload FROM K WHERE id = 1500").unwrap();
    println!("EVIDENCE point stats {:?}", o3.stats);
    println!("EVIDENCE data.gdb pages = {}", fs::metadata(dir.join("data.gdb")).unwrap().len() / 4096);
}
