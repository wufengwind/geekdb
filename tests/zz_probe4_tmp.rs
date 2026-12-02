#[test]
fn probe_row_bytes() {
    use geekdb::v1::{Config, Database};
    use geekdb::Value;
    use std::fs::{self, OpenOptions};
    use std::io::{Read, Seek, SeekFrom};
    use std::path::PathBuf;
    let mut d = std::env::temp_dir();
    d.push(format!("probe_row_{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    let db = Database::open_with_config(&d, Config { buffer_pool_bytes: 8 * 1024 * 1024, wal_checkpoint_threshold_bytes: 0, ..Default::default() }).unwrap();
    let mut s = db.session().unwrap();
    s.execute("CREATE TABLE r (id BIGINT PRIMARY KEY, b BOOLEAN, t TEXT)").unwrap();
    s.execute("INSERT INTO r VALUES (1, TRUE, 'hello')").unwrap();
    s.execute("INSERT INTO r VALUES (2, FALSE, 'x')").unwrap();
    s.execute("INSERT INTO r VALUES (3, NULL, 'y')").unwrap();
    s.execute("INSERT INTO r VALUES (4, TRUE, 'z')").unwrap();
    db.checkpoint().unwrap();
    drop(s);
    drop(db);
    let mut f = OpenOptions::new().read(true).open(d.join("data.gdb")).unwrap();
    let len = f.metadata().unwrap().len();
    println!("file len={len} pages={}", len / 4096);
    for pid in 0..len / 4096 {
        f.seek(SeekFrom::Start(pid * 4096)).unwrap();
        let mut p = [0u8; 4096];
        f.read_exact(&mut p).unwrap();
        if p[0] == 4 && pid > 1 {
            let cnt = u16::from_le_bytes([p[16], p[17]]) as usize;
            println!("LEAF page {pid} cells={cnt} right={}", u32::from_le_bytes([p[20], p[21], p[22], p[23]]));
            for slot in 0..cnt.min(3) {
                let off = u16::from_le_bytes([p[28 + slot * 2], p[29 + slot * 2]]) as usize;
                let klen = u16::from_le_bytes([p[off], p[off + 1]]) as usize;
                let key = &p[off + 2..off + 2 + klen];
                let kind = p[off + 2 + klen];
                let vlen = u32::from_le_bytes([p[off + 3 + klen], p[off + 4 + klen], p[off + 5 + klen], p[off + 6 + klen]]) as usize;
                let val = &p[off + 7 + klen..off + 7 + klen + vlen.min(64)];
                println!("  cell{slot} key={} kind={kind} vlen={vlen} val={:?}", key.iter().map(|b| format!("{b:02x}")).collect::<String>(), String::from_utf8_lossy(val));
            }
        }
    }
    let _ = fs::remove_dir_all(&d);
}
