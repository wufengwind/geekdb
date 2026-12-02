use geekdb::v1::{Config, Database};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn td(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("zzp5b-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn overflow_shape() {
    let dir = td("a");
    let db = Database::open_with_config(&dir, Config::default()).unwrap();
    let mut s = db.session().unwrap();
    s.execute("CREATE TABLE T (id BIGINT PRIMARY KEY, payload TEXT)").unwrap();
    for i in 1..=60u64 {
        let len = 100 + i as usize * 60;
        let p: String = (0..len).map(|k| (b'a' + (k % 26) as u8) as char).collect();
        s.execute(&format!("INSERT INTO T VALUES ({i}, '{p}')")).unwrap();
    }
    db.checkpoint().unwrap();
    let raw = fs::read(dir.join("data.gdb")).unwrap();
    let npages = raw.len() / 4096;
    let mut kinds: BTreeMap<u8, usize> = BTreeMap::new();
    let mut max_inline = 0usize;
    let mut overflow_cells = Vec::new();
    for idx in 1..npages {
        let chunk = &raw[idx * 4096..idx * 4096 + 4096];
        if chunk[0] != 4 {
            continue;
        }
        let count = u16::from_le_bytes(chunk[16..18].try_into().unwrap()) as usize;
        let free = u16::from_le_bytes(chunk[18..20].try_into().unwrap());
        let cs = u16::from_le_bytes(chunk[20..22].try_into().unwrap());
        let rs = u32::from_le_bytes(chunk[22..26].try_into().unwrap());
        for slot in 0..count {
            let off = u16::from_le_bytes(chunk[28 + slot * 2..30 + slot * 2].try_into().unwrap()) as usize;
            let klen = u16::from_le_bytes(chunk[off..off + 2].try_into().unwrap()) as usize;
            let o = off + 2 + klen;
            let kind = chunk[o];
            *kinds.entry(kind).or_default() += 1;
            if kind == 0 {
                let vlen = u32::from_le_bytes(chunk[o + 1..o + 5].try_into().unwrap()) as usize;
                max_inline = max_inline.max(vlen);
            } else {
                let a = u32::from_le_bytes(chunk[o + 1..o + 5].try_into().unwrap());
                let b = u32::from_le_bytes(chunk[o + 5..o + 9].try_into().unwrap());
                let c = u32::from_le_bytes(chunk[o + 9..o + 13].try_into().unwrap());
                println!("CELL leaf={idx} kind=1 words=[{a},{b},{c}] bytes={:02x?} key={:02x?}", &chunk[o+1..o+13], &chunk[off+2..off+2+klen]);
                overflow_cells.push((idx, b, c));
            }
        }
        let _ = (free, cs, rs);
    }
    println!("EVIDENCE kinds {kinds:?} max_inline={max_inline} overflow_cells={}", overflow_cells.len());
    if let Some((leaf, first, total)) = overflow_cells.first() {
        println!("first overflow cell leaf={leaf} first={first} total={total}");
        let mut id = *first;
        let mut bytes = Vec::new();
        let mut hops = 0;
        while id != 0 && hops < 60 {
            let p = &raw[id as usize * 4096..id as usize * 4096 + 4096];
            println!("overflow page {id} type={} next={} dlen={}", p[0], u32::from_le_bytes(p[16..20].try_into().unwrap()), u16::from_le_bytes(p[20..22].try_into().unwrap()));
            let dl = u16::from_le_bytes(p[20..22].try_into().unwrap()) as usize;
            bytes.extend_from_slice(&p[24..24 + dl]);
            id = u32::from_le_bytes(p[16..20].try_into().unwrap());
            hops += 1;
        }
        println!("assembled={} head={} tail={}", bytes.len(), String::from_utf8_lossy(&bytes[..80.min(bytes.len())]), String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(40)..]));
        println!("json-ish: {}", String::from_utf8_lossy(&bytes[..bytes.len().min(120)]));
    }
    println!("pages={npages}");
    let rows = {
        let mut st = s.prepare("SELECT payload FROM T WHERE id = 60").unwrap();
        st.bind(&[geekdb::Value::BigInt(60)]).unwrap();
        let mut r = st.query(&mut s).unwrap();
        let mut out = Vec::new();
        while let Some(x) = r.next() { out.push(x.unwrap()); }
        out
    };
    println!("sql payload len for id60 = {}", match &rows[0][0] { geekdb::Value::Text(t) => t.len(), _ => 0 });
}
