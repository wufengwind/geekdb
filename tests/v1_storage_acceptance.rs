//! v1 存储与恢复独立验收测试(R01 / R02 / R03 / R04 / R06)。
//!
//! 本文件由存储恢复 QA 独立编写,只使用 `geekdb::v1` 公开 API,不依赖任何
//! kernel 私有函数。磁盘格式与 WAL 记录格式按照冻结规格
//! `spec/v1/storage-format.md` 与 `spec/v1/wal-checkpoint.md` 在本文件内
//! 独立解析,用于结构断言。
//!
//! 阈值全部来自 `spec/PRODUCT_REQUIREMENTS_V1.md`、`DEVELOPMENT_PLAN.md`
//! 与 `spec/v1/acceptance-map.md`,不来自实现输出。
//!
//! 运行:
//!   cargo test --release --test v1_storage_acceptance
//!       (R01/R02/R03/R06 全部执行,无 ignored/skipped)
//!   cargo test --release --test v1_storage_acceptance --features failpoints
//!       (额外执行 R04 崩溃矩阵)
//!
//! R01/R03 的大数据集由测试父进程生成到临时 SQL 文件,由**独立子进程**流式
//! 加载;RSS 由父进程读取 `/proc/<子进程 pid>/status` 的 `VmHWM`,因此数据
//! 生成与测试框架内存不计入被测进程。R04 通过产品自带 failpoint 令真实子
//! 进程 `abort()`;进程 abort 不等价于真实掉电(page cache 仍存活),只验证
//! 崩溃点之后的逻辑不一致状态。

// ===========================================================================
// 冻结阈值常量(来源见注释,均为规格值)
// ===========================================================================

/// V1 页面大小,spec/v1/storage-format.md §1。
#[allow(dead_code)]
const PAGE_SIZE: usize = 4096;
/// spec/v1/storage-format.md §2。
#[allow(dead_code)]
const META_MAGIC: u32 = 0x3142_4447;
/// spec/v1/storage-format.md §2(v1 格式版本)。
#[allow(dead_code)]
const FORMAT_VERSION: u16 = 2;
/// spec/v1/storage-format.md §1 页类型。
#[allow(dead_code)]
const PAGE_META: u8 = 1;
#[allow(dead_code)]
const PAGE_FREE: u8 = 2;
#[allow(dead_code)]
const PAGE_INTERNAL: u8 = 3;
#[allow(dead_code)]
const PAGE_LEAF: u8 = 4;
#[allow(dead_code)]
const PAGE_OVERFLOW: u8 = 5;
/// spec/v1/wal-checkpoint.md §1。
#[allow(dead_code)]
const WAL_MAGIC: u32 = 0x4C41_5747;
#[allow(dead_code)]
const WAL_VERSION: u16 = 2;
#[allow(dead_code)]
const WAL_HEADER_LEN: usize = 32;
#[allow(dead_code)]
const RECORD_COMMIT: u8 = 1;
#[allow(dead_code)]
const RECORD_CHECKPOINT: u8 = 2;

/// R01:PRODUCT_REQUIREMENTS_V1 §R01 + 计划 §1.3(≥256 MiB 用户数据,8 MiB 池)。
#[allow(dead_code)]
const R01_MIN_USER_PAYLOAD_BYTES: u64 = 256 * 1024 * 1024;
#[allow(dead_code)]
const R01_ROWS: u64 = 180_000;
#[allow(dead_code)]
const R01_PAYLOAD_LEN: usize = 1500;
#[allow(dead_code)]
const R01_BUFFER_POOL_BYTES: usize = 8 * 1024 * 1024;
/// DEVELOPMENT_PLAN R01 场景 1:峰值 RSS < 128 MiB。
#[allow(dead_code)]
const R01_MAX_RSS_KIB: u64 = 128 * 1024;
#[allow(dead_code)]
const R01_BATCH_ROWS: u64 = 200;
#[allow(dead_code)]
const R01_KEYSET_PAGE_ROWS: i64 = 2000;
#[allow(dead_code)]
const R01_SEED: u64 = 0x01010001;

/// R02:acceptance-map R02(100k 行,1000 次主键点查,页数 < 全表扫描 5%)。
#[allow(dead_code)]
const R02_ROWS: u64 = 100_000;
#[allow(dead_code)]
const R02_POINT_LOOKUPS: u64 = 1000;
#[allow(dead_code)]
const R02_SEED: u64 = 0x02020002;
/// spec/v1/storage-format.md §3.6:超过该长度的编码行必须整行进 overflow 链。
#[allow(dead_code)]
const MAX_INLINE_ROW: usize = 2048;

/// R03:PRODUCT_REQUIREMENTS_V1 §R03 + acceptance-map R03(≥100 MiB,单行更新
/// 后新增 WAL < 1 MiB)。
#[allow(dead_code)]
const R03_MIN_USER_PAYLOAD_BYTES: u64 = 100 * 1024 * 1024;
#[allow(dead_code)]
const R03_MAX_WAL_PER_COMMIT: u64 = 1024 * 1024;
#[allow(dead_code)]
const R03_ROWS: u64 = 70_000;
#[allow(dead_code)]
const R03_PAYLOAD_LEN: usize = 1500;
#[allow(dead_code)]
const R03_SEED: u64 = 0x03030003;
#[allow(dead_code)]
const R03_EXTRA_TABLES: u64 = 64;

/// R04:independent-acceptance.md §R04(6 个边界 × ≥20 个固定 seed)。
#[allow(dead_code)]
const R04_BOUNDARIES: [&str; 6] = [
    "v1_wal_mid_write",
    "v1_wal_after_sync",
    "v1_pager_mid_flush",
    "v1_checkpoint_after_flush",
    "v1_checkpoint_after_publish",
    "v1_checkpoint_before_delete",
];
#[allow(dead_code)]
const R04_SEEDS_PER_BOUNDARY: u64 = 20;

/// R06 固定种子(仅用于生成 payload 内容,不影响断言阈值)。
const R06_SEED: u64 = 0x06060006;

use geekdb::v1::{Config, Database, ExecStats, OutcomeKind};
use geekdb::{DbError, Row, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

// ===========================================================================
// 确定性数据生成(测试侧,固定 seed,不使用时间/熵)
// ===========================================================================

/// splitmix64:固定 seed 下的确定性随机流。
fn rng_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 行 payload:仅由 (seed, key, len) 决定,大/小写交替字母 + 两位 hex 校验段。
/// 只用 `[A-Za-z0-9]`,避免 SQL 引号/转义歧义。
fn row_payload(seed: u64, key: u64, len: usize) -> String {
    let mut s = String::with_capacity(len + 8);
    let mut i = 0usize;
    while i < len.saturating_sub(2) {
        let n = ((seed ^ key.wrapping_mul(0x9E37_79B9_7F4A_7C15)).rotate_left((7 + (i % 24)) as u32)
            >> (i % 17))
            ^ (i as u64).wrapping_mul(0x1000_0000_1B33);
        let letter = if i % 2 == 0 {
            (b'a' + (n % 26) as u8) as char
        } else {
            (b'A' + ((n >> 8) % 26) as u8) as char
        };
        s.push(letter);
        i += 1;
    }
    s.push_str(&format!("{:02X}", ((seed >> ((key % 4) * 8)) ^ key) as u8));
    s
}

fn digit(v: u64) -> char {
    char::from(b'0' + (v % 10) as u8)
}

// ===========================================================================
// CRC32(IEEE 802.3)独立实现 —— 仅用于测试侧解析磁盘/WAL,不要求与
// 产品实现同源。
// ===========================================================================

fn crc32_table() -> &'static [u32; 256] {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for i in 0..256u32 {
            let mut c = i;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            t[i as usize] = c;
        }
        t
    })
}

/// crc32(IEEE, init 0, no final xor),与 storage-format.md §5 /
/// wal-checkpoint.md §2 规定一致;实现独立,供测试断言使用。
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let table = crc32_table();
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

fn page_checksum(page: &[u8]) -> u32 {
    let mut buf = Vec::with_capacity(page.len());
    buf.extend_from_slice(&page[0..12]);
    buf.extend_from_slice(&page[16..]);
    crc32_ieee(&buf)
}

fn wal_record_checksum(body: &[u8]) -> u32 {
    crc32_ieee(body)
}

// ===========================================================================
// 独立磁盘读取器(按冻结格式解析,不复用 kernel 代码)
// ===========================================================================

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum DiskErr {
    ShortFile,
    BadChecksum { page: u32, stored: u32, computed: u32 },
    BadMagic { page: u32, got: u32 },
    BadVersion { page: u32, got: u16 },
    BadPageSize { page: u32, got: u32 },
    BadPageType { page: u32, got: u8 },
    Internal(String),
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct MetaDisk {
    magic: u32,
    version: u16,
    page_size: u32,
    catalog_root: u32,
    freelist_head: u32,
    freelist_count: u32,
    next_table_id: u64,
    last_checkpoint_lsn: u64,
    total_pages: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct LeafCell {
    key: Vec<u8>,
    value_kind: u8,
    inline: Vec<u8>,
    overflow_first: u32,
    overflow_total: u32,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct InternalCell {
    key: Vec<u8>,
    child: u32,
}

#[allow(dead_code)]
struct DiskFile {
    file: File,
    path: PathBuf,
    len: u64,
}

#[allow(dead_code)]
impl DiskFile {
    fn open(path: &Path) -> DiskFile {
        let file = OpenOptions::new().read(true).open(path).expect("open data.gdb");
        let len = file.metadata().expect("meta").len();
        DiskFile { file, path: path.to_path_buf(), len }
    }

    fn page_count(&self) -> u64 {
        self.len / PAGE_SIZE as u64
    }

    fn read_page(&mut self, id: u32) -> Result<[u8; PAGE_SIZE], DiskErr> {
        if u64::from(id) >= self.page_count() {
            return Err(DiskErr::ShortFile);
        }
        self.file
            .seek(SeekFrom::Start(u64::from(id) * PAGE_SIZE as u64))
            .expect("seek");
        let mut buf = [0u8; PAGE_SIZE];
        match self.file.read_exact(&mut buf) {
            Ok(()) => {}
            Err(_) => return Err(DiskErr::ShortFile),
        }
        Ok(buf)
    }

    fn read_validated(&mut self, id: u32, want_type: u8) -> Result<[u8; PAGE_SIZE], DiskErr> {
        let page = self.read_page(id)?;
        let stored = u32::from_le_bytes(page[12..16].try_into().unwrap());
        let computed = page_checksum(&page);
        if stored != computed {
            return Err(DiskErr::BadChecksum { page: id, stored, computed });
        }
        if page[0] != want_type {
            return Err(DiskErr::BadPageType { page: id, got: page[0] });
        }
        Ok(page)
    }

    fn read_meta(&mut self) -> Result<MetaDisk, DiskErr> {
        let page = self.read_validated(0, PAGE_META)?;
        let magic = u32::from_le_bytes(page[16..20].try_into().unwrap());
        let version = u16::from_le_bytes(page[20..22].try_into().unwrap());
        let page_size = u32::from_le_bytes(page[24..28].try_into().unwrap());
        if magic != META_MAGIC {
            return Err(DiskErr::BadMagic { page: 0, got: magic });
        }
        if version != FORMAT_VERSION {
            return Err(DiskErr::BadVersion { page: 0, got: version });
        }
        if page_size as usize != PAGE_SIZE {
            return Err(DiskErr::BadPageSize { page: 0, got: page_size });
        }
        Ok(MetaDisk {
            magic,
            version,
            page_size,
            catalog_root: u32::from_le_bytes(page[28..32].try_into().unwrap()),
            freelist_head: u32::from_le_bytes(page[32..36].try_into().unwrap()),
            freelist_count: u32::from_le_bytes(page[36..40].try_into().unwrap()),
            next_table_id: u64::from_le_bytes(page[40..48].try_into().unwrap()),
            last_checkpoint_lsn: u64::from_le_bytes(page[48..56].try_into().unwrap()),
            total_pages: u64::from_le_bytes(page[56..64].try_into().unwrap()),
        })
    }

    fn leaf_cells(&mut self, id: u32) -> Result<Vec<LeafCell>, DiskErr> {
        let page = self.read_validated(id, PAGE_LEAF)?;
        let count = u16::from_le_bytes(page[16..18].try_into().unwrap()) as usize;
        if count > 512 {
            return Err(DiskErr::Internal(format!(
                "leaf {id} cell_count {count} exceeds format limit 512"
            )));
        }
        let mut out = Vec::with_capacity(count);
        for slot in 0..count {
            let soff = 28 + slot * 2;
            if soff + 2 > PAGE_SIZE {
                return Err(DiskErr::Internal(format!("leaf {id} slot table overflow")));
            }
            let off = u16::from_le_bytes(page[soff..soff + 2].try_into().unwrap()) as usize;
            if off + 7 > PAGE_SIZE {
                return Err(DiskErr::Internal(format!("leaf {id} cell offset {off} out of range")));
            }
            let klen = u16::from_le_bytes(page[off..off + 2].try_into().unwrap()) as usize;
            if klen > 1024 || off + 7 + klen > PAGE_SIZE {
                return Err(DiskErr::Internal(format!("leaf {id} key length {klen} invalid")));
            }
            let key = page[off + 2..off + 2 + klen].to_vec();
            let value_kind = page[off + 2 + klen];
            if value_kind > 1 {
                return Err(DiskErr::Internal(format!(
                    "leaf {id} unknown value kind {value_kind}"
                )));
            }
            let vlen = u32::from_le_bytes(page[off + 3 + klen..off + 7 + klen].try_into().unwrap()) as usize;
            if value_kind == 0 && off + 7 + klen + vlen > PAGE_SIZE {
                return Err(DiskErr::Internal(format!("leaf {id} inline value overruns page")));
            }
            let inline = if value_kind == 0 {
                page[off + 7 + klen..off + 7 + klen + vlen].to_vec()
            } else {
                Vec::new()
            };
            let (first, total) = if value_kind == 1 {
                if vlen != 8 || off + 7 + klen + 8 > PAGE_SIZE {
                    return Err(DiskErr::Internal(format!(
                        "leaf {id} overflow locator length {vlen} != 8"
                    )));
                }
                (
                    u32::from_le_bytes(page[off + 7 + klen..off + 11 + klen].try_into().unwrap()),
                    u32::from_le_bytes(page[off + 11 + klen..off + 15 + klen].try_into().unwrap()),
                )
            } else {
                (0, 0)
            };
            out.push(LeafCell {
                key,
                value_kind,
                inline,
                overflow_first: first,
                overflow_total: total as u32,
            });
        }
        Ok(out)
    }

    fn internal_cells(&mut self, id: u32) -> Result<(Vec<InternalCell>, u32), DiskErr> {
        let page = self.read_validated(id, PAGE_INTERNAL)?;
        let count = u16::from_le_bytes(page[16..18].try_into().unwrap()) as usize;
        let rightmost = u32::from_le_bytes(page[20..24].try_into().unwrap());
        if count > 512 {
            return Err(DiskErr::Internal(format!(
                "internal {id} cell_count {count} exceeds format limit 512"
            )));
        }
        let mut out = Vec::with_capacity(count);
        for slot in 0..count {
            let off = u16::from_le_bytes(page[28 + slot * 2..30 + slot * 2].try_into().unwrap()) as usize;
            let klen = u16::from_le_bytes(page[off..off + 2].try_into().unwrap()) as usize;
            if klen > 1024 || off + 6 + klen > PAGE_SIZE {
                return Err(DiskErr::Internal(format!("internal {id} cell {slot} malformed")));
            }
            out.push(InternalCell {
                key: page[off + 2..off + 2 + klen].to_vec(),
                child: u32::from_le_bytes(page[off + 2 + klen..off + 6 + klen].try_into().unwrap()),
            });
        }
        Ok((out, rightmost))
    }

    /// 读取叶子 cell 的值:内联直接返回,溢出走溢出页链(长度必须等于 total_len)。
    fn cell_value(&mut self, cell: &LeafCell) -> Result<Vec<u8>, DiskErr> {
        if cell.value_kind == 0 {
            return Ok(cell.inline.clone());
        }
        let mut out = Vec::new();
        let mut id = cell.overflow_first;
        let mut hops = 0usize;
        let mut last_next = u32::MAX;
        while id != 0 {
            hops += 1;
            if hops > 100_000 {
                return Err(DiskErr::Internal("overflow chain loop".into()));
            }
            let page = self.read_validated(id, PAGE_OVERFLOW)?;
            last_next = u32::from_le_bytes(page[16..20].try_into().unwrap());
            if last_next == id {
                return Err(DiskErr::Internal(format!(
                    "overflow page {id} self-references next pointer"
                )));
            }
            let dlen = u16::from_le_bytes(page[20..22].try_into().unwrap()) as usize;
            if 24 + dlen > PAGE_SIZE {
                return Err(DiskErr::Internal(format!(
                    "overflow page {id} data length {dlen} out of range"
                )));
            }
            out.extend_from_slice(&page[24..24 + dlen]);
            id = last_next;
        }
        if out.len() as u32 != cell.overflow_total {
            return Err(DiskErr::Internal(format!(
                "overflow chain produced {} bytes, locator declares {}",
                out.len(),
                cell.overflow_total
            )));
        }
        Ok(out)
    }

    /// 叶子 right_sibling:storage-format.md §3.4 偏移 22。
    fn leaf_right_sibling(&mut self, id: u32) -> Result<u32, DiskErr> {
        let page = self.read_validated(id, PAGE_LEAF)?;
        Ok(u32::from_le_bytes(page[22..26].try_into().unwrap()))
    }

    /// 沿 meta 单链遍历 freelist,返回集合与链长。
    fn walk_freelist(&mut self, meta: &MetaDisk) -> Result<(BTreeSet<u32>, usize), DiskErr> {
        let mut seen = BTreeSet::new();
        let mut id = meta.freelist_head;
        while id != 0 {
            if !seen.insert(id) {
                return Err(DiskErr::Internal(format!(
                    "freelist revisits page {id}: cycle"
                )));
            }
            if u64::from(id) >= self.page_count() {
                return Err(DiskErr::Internal(format!(
                    "freelist page {id} beyond EOF {}",
                    self.page_count()
                )));
            }
            let page = self.read_validated(id, PAGE_FREE)?;
            id = u32::from_le_bytes(page[16..20].try_into().unwrap());
        }
        let chain_len = seen.len();
        if chain_len != meta.freelist_count as usize {
            return Err(DiskErr::Internal(format!(
                "freelist chain length {} != meta.freelist_count {}",
                chain_len,
                meta.freelist_count
            )));
        }
        Ok((seen, chain_len))
    }
}

fn u16_at(p: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(p[o..o + 2].try_into().unwrap())
}
fn u32_at(p: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(p[o..o + 4].try_into().unwrap())
}
fn u64_at(p: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(p[o..o + 8].try_into().unwrap())
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Kv {
    Null,
    Bool(bool),
    Int(i64),
    Text(String),
}

/// 冻结 key 序(storage-format.md §6):NULL < Boolean < BigInt < Text。
#[allow(dead_code)]
fn kv_cmp(a: &[Kv], b: &[Kv]) -> std::cmp::Ordering {
    a.cmp(b)
}

/// 冻结 key 解码(storage-format.md §6):
/// Null=0x00, Boolean=false/true=0x01/0x02, BigInt=0x03+8B(xor 0x8000…),
/// Text=0x04+bytes(0x00 转义为 0x00 0xFF)+终止 0x00。
fn decode_key(bytes: &[u8]) -> Result<Vec<Kv>, String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            0x00 => {
                out.push(Kv::Null);
                i += 1;
            }
            0x01 => {
                out.push(Kv::Bool(false));
                i += 1;
            }
            0x02 => {
                out.push(Kv::Bool(true));
                i += 1;
            }
            0x03 => {
                if i + 9 > bytes.len() {
                    return Err("bigint key truncated".into());
                }
                let raw = u64::from_be_bytes(bytes[i + 1..i + 9].try_into().unwrap());
                out.push(Kv::Int((raw ^ 0x8000_0000_0000_0000) as i64));
                i += 9;
            }
            0x04 => {
                i += 1;
                let mut raw = Vec::new();
                let mut closed = false;
                while i < bytes.len() {
                    if bytes[i] == 0x00 {
                        if i + 1 < bytes.len() && bytes[i + 1] == 0xFF {
                            raw.push(0u8);
                            i += 2;
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        raw.push(bytes[i]);
                        i += 1;
                    }
                }
                if !closed {
                    return Err("text key missing 0x00 terminator".into());
                }
                out.push(Kv::Text(String::from_utf8_lossy(&raw).into_owned()));
            }
            tag => return Err(format!("unknown key tag 0x{tag:02x}")),
        }
    }
    Ok(out)
}

/// 冻结 key 编码(测试侧独立实现,用于断言磁盘 key 与期望一致)。
fn encode_bigint_key(v: i64) -> Vec<u8> {
    let mut out = vec![0x03];
    out.extend_from_slice(&((v as u64) ^ 0x8000_0000_0000_0000).to_be_bytes());
    out
}

fn encode_text_key(s: &str) -> Vec<u8> {
    let mut out = vec![0x04];
    for &b in s.as_bytes() {
        out.push(b);
        if b == 0 {
            out.push(0xFF);
        }
    }
    out.push(0x00);
    out
}

/// v1 行 blob 解码(storage-format.md §3.4:行 blob = `serde_json::to_vec(&Row)`,
/// `Row = Vec<Value>`,v1 类型只有 BIGINT/BOOLEAN/TEXT)。测试侧独立解析。
pub fn decode_row_blob(bytes: &[u8]) -> Result<Vec<Value>, String> {
    let s = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    parse_json_array(s)
}

/// 返回 `s` 起始处一个 JSON 值(不含数组/对象)的字节长度。
pub fn json_value_len(s: &str) -> Result<usize, String> {
    let b = s.as_bytes();
    if b.is_empty() {
        return Err("empty json value".into());
    }
    match b[0] {
        b'"' => {
            let mut i = 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if b[i] == b'"' {
                    return Ok(i + 1);
                }
                i += 1;
            }
            Err("unterminated json string".into())
        }
        b'n' => {
            if s.starts_with("null") {
                Ok(4)
            } else {
                Err("bad literal".into())
            }
        }
        b't' => {
            if s.starts_with("true") {
                Ok(4)
            } else {
                Err("bad literal".into())
            }
        }
        b'f' => {
            if s.starts_with("false") {
                Ok(5)
            } else {
                Err("bad literal".into())
            }
        }
        b'-' | b'0'..=b'9' => {
            let mut i = 0;
            while i < b.len() && (b[i].is_ascii_digit() || matches!(b[i], b'.' | b'e' | b'E' | b'+' | b'-')) {
                i += 1;
            }
            Ok(i)
        }
        c => Err(format!("unexpected json value byte {c:?}")),
    }
}

/// 极简 JSON 数组解析(只为独立校验磁盘 catalog/row 编码,不依赖 serde)。
pub fn parse_json_array(s: &str) -> Result<Vec<Value>, String> {
    let b = s.as_bytes();
    let mut i = 0usize;
    fn skip(b: &[u8], i: &mut usize) {
        while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\n' | b'\r') {
            *i += 1;
        }
    }
    skip(b, &mut i);
    if i >= b.len() || b[i] != b'[' {
        return Err("json array expected".into());
    }
    i += 1;
    let mut out = Vec::new();
    skip(b, &mut i);
    if i < b.len() && b[i] == b']' {
        return Ok(out);
    }
    loop {
        skip(b, &mut i);
        if i >= b.len() {
            return Err("json truncated".into());
        }
        match b[i] {
            b'"' => {
                i += 1;
                let mut raw = Vec::new();
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                        let e = b[i];
                        raw.push(match e {
                            b'n' => b'\n',
                            b't' => b'\t',
                            b'r' => b'\r',
                            b'\\' => b'\\',
                            b'"' => b'"',
                            c => c,
                        });
                        i += 1;
                    } else {
                        raw.push(b[i]);
                        i += 1;
                    }
                }
                i += 1;
                out.push(Value::Text(String::from_utf8_lossy(&raw).into_owned()));
            }
            b'n' => {
                if s[i..].starts_with("null") {
                    out.push(Value::Null);
                    i += 4;
                } else {
                    return Err("bad literal".into());
                }
            }
            b't' => {
                if s[i..].starts_with("true") {
                    out.push(Value::Boolean(true));
                    i += 4;
                } else {
                    return Err("bad literal".into());
                }
            }
            b'f' => {
                if s[i..].starts_with("false") {
                    out.push(Value::Boolean(false));
                    i += 5;
                } else {
                    return Err("bad literal".into());
                }
            }
            b'-' | b'0'..=b'9' => {
                let start = i;
                if b[i] == b'-' {
                    i += 1;
                }
                let mut is_float = false;
                while i < b.len() && (b[i].is_ascii_digit() || matches!(b[i], b'.' | b'e' | b'E' | b'+' | b'-')) {
                    if matches!(b[i], b'.' | b'e' | b'E') {
                        is_float = true;
                    }
                    i += 1;
                }
                let num = &s[start..i];
                if is_float {
                    return Err(format!("unexpected non-integer json number {num}"));
                }
                out.push(Value::BigInt(num.parse::<i64>().map_err(|e| e.to_string())?));
            }
            b'{' => {
                // 冻结编码:Value 是 serde 外部标签枚举,例如 {"BigInt":1} / {"Text":"x"}。
                i += 1;
                skip(b, &mut i);
                if i >= b.len() || b[i] != b'"' {
                    return Err("json object key must be a string".into());
                }
                i += 1;
                let kstart = i;
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
                let tag = s[kstart..i].to_string();
                i += 1;
                skip(b, &mut i);
                if i >= b.len() || b[i] != b':' {
                    return Err("json object missing ':'".into());
                }
                i += 1;
                skip(b, &mut i);
                let consumed = json_value_len(&s[i..])?;
                let payload = parse_json_array(&format!("[{}]", &s[i..i + consumed]))?;
                let val = payload.into_iter().next().ok_or("json object missing value")?;
                i += consumed;
                skip(b, &mut i);
                if i >= b.len() || b[i] != b'}' {
                    return Err("json object not terminated".into());
                }
                i += 1;
                let v = match tag.as_str() {
                    "BigInt" => match val {
                        Value::BigInt(_) => val,
                        o => return Err(format!("BigInt tag with non-integer payload {o:?}")),
                    },
                    "Boolean" => match val {
                        Value::Boolean(_) => val,
                        o => return Err(format!("Boolean tag with non-boolean payload {o:?}")),
                    },
                    "Text" => match val {
                        Value::Text(_) => val,
                        o => return Err(format!("Text tag with non-string payload {o:?}")),
                    },
                    "Null" => Value::Null,
                    other => return Err(format!("unknown Value variant tag {other:?}")),
                };
                out.push(v);
            }
            c => return Err(format!("unexpected json byte {c:?}")),
        }
        skip(b, &mut i);
        if i < b.len() && b[i] == b',' {
            i += 1;
            continue;
        }
        if i < b.len() && b[i] == b']' {
            break;
        }
        return Err("json array not terminated".into());
    }
    Ok(out)
}

// ===========================================================================
// 独立 WAL 读取器(wal-checkpoint.md §1–§3)
// ===========================================================================

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct WalRecord {
    segment_seq: u64,
    offset: u64,
    length: usize,
    kind: u8,
    txn_id: u64,
    lsn: u64,
    /// 完整且 CRC 合法。
    intact: bool,
    /// 若为 commit 记录:携带的 page id 列表。
    pages: Vec<u32>,
    /// 若为 checkpoint 记录:checkpoint_lsn 与 meta 页号。
    checkpoint_lsn: Option<u64>,
    /// 若为 checkpoint 记录:随记录发布的 meta 页后像(4096 字节)。
    checkpoint_meta: Option<Vec<u8>>,
    /// 记录是否被 CRC 校验截断(即其后没有更多有效记录)。
    truncated_here: bool,
}

#[allow(dead_code)]
struct WalView {
    segments: Vec<(u64, PathBuf, u64)>,
    records: Vec<WalRecord>,
    /// 第一个无效/撕裂位置(全局字节偏移按段内计算)。
    tail_torn: Option<(u64, u64, usize)>,
}

#[allow(dead_code)]
impl WalView {
    fn load(dir: &Path) -> WalView {
        let wal_dir = dir.join("wal");
        let mut segments = Vec::new();
        if wal_dir.exists() {
            for entry in fs::read_dir(&wal_dir).expect("read wal dir") {
                let path = entry.expect("entry").path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let rest = match name.strip_prefix("wal-") {
                    Some(r) => r,
                    None => continue,
                };
                let num = match rest.strip_suffix(".log") {
                    Some(n) => n,
                    None => continue,
                };
                let seq: u64 = num.parse().expect("segment sequence digits");
                let len = fs::metadata(&path).expect("segment metadata").len();
                segments.push((seq, path, len));
            }
        }
        segments.sort();
        let mut records = Vec::new();
        let mut tail_torn = None;
        for (seq, path, len) in &segments {
            let bytes = fs::read(path).expect("read segment");
            let mut off = 0usize;
            while off < bytes.len() {
                if off + WAL_HEADER_LEN > bytes.len() {
                    tail_torn = Some((*seq, off as u64, bytes.len() - off));
                    break;
                }
                let rec_len = u32_at(&bytes, off) as usize;
                let magic = u32_at(&bytes, off + 4);
                let version = u16_at(&bytes, off + 8);
                let kind = bytes[off + 10];
                let txn_id = u64_at(&bytes, off + 12);
                let lsn = u64_at(&bytes, off + 20);
                let payload_len = u32_at(&bytes, off + 28) as usize;
                let consistent = rec_len >= WAL_HEADER_LEN + 4
                    && rec_len == WAL_HEADER_LEN + payload_len + 4
                    && magic == WAL_MAGIC
                    && version == WAL_VERSION
                    && (kind == RECORD_COMMIT || kind == RECORD_CHECKPOINT);
                let fits = off + rec_len <= bytes.len();
                let crc_ok = fits && {
                    let body = &bytes[off + 4..off + rec_len - 4];
                    let stored = u32_at(&bytes, off + rec_len - 4);
                    wal_record_checksum(body) == stored
                };
                if !consistent || !fits || !crc_ok {
                    tail_torn = Some((*seq, off as u64, bytes.len() - off));
                    break;
                }
                let mut pages = Vec::new();
                let mut checkpoint_lsn = None;
                let mut checkpoint_meta: Option<Vec<u8>> = None;
                let payload = &bytes[off + WAL_HEADER_LEN..off + WAL_HEADER_LEN + payload_len];
                if kind == RECORD_COMMIT {
                    if payload.len() < 4 {
                        tail_torn = Some((*seq, off as u64, bytes.len() - off));
                        break;
                    }
                    let count = u32_at(payload, 0) as usize;
                    let mut p = 4usize;
                    let mut ok = true;
                    for _ in 0..count {
                        if p + 4 + PAGE_SIZE > payload.len() {
                            ok = false;
                            break;
                        }
                        pages.push(u32_at(payload, p));
                        p += 4 + PAGE_SIZE;
                    }
                    if !ok || p != payload.len() {
                        tail_torn = Some((*seq, off as u64, bytes.len() - off));
                        break;
                    }
                } else {
                    if payload.len() < 8 + PAGE_SIZE {
                        tail_torn = Some((*seq, off as u64, bytes.len() - off));
                        break;
                    }
                    checkpoint_lsn = Some(u64_at(payload, 0));
                    checkpoint_meta = Some(payload[8..8 + PAGE_SIZE].to_vec());
                }
                records.push(WalRecord {
                    segment_seq: *seq,
                    offset: off as u64,
                    length: rec_len,
                    kind,
                    txn_id,
                    lsn,
                    intact: true,
                    pages,
                    checkpoint_lsn,
                    checkpoint_meta,
                    truncated_here: false,
                });
                off += rec_len;
            }
            let _ = len;
        }
        WalView { segments, records, tail_torn }
    }

    fn total_bytes(&self) -> u64 {
        self.segments.iter().map(|(_, _, l)| *l).sum()
    }

    fn segment_ids(&self) -> Vec<u64> {
        self.segments.iter().map(|(s, _, _)| *s).collect()
    }

    fn commit_records(&self) -> impl Iterator<Item = &WalRecord> {
        self.records.iter().filter(|r| r.kind == RECORD_COMMIT)
    }
}

// ===========================================================================
// 测试辅助:临时目录、子进程、RSS
// ===========================================================================

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!(
        "gdb_acc_{}_{}_{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn v1_config(pool_bytes: usize) -> Config {
    Config {
        buffer_pool_bytes: pool_bytes,
        ..Default::default()
    }
}

/// 当前测试二进制(libtest):`--exact <name>` 让子进程只跑指定函数。
fn spawn_child(test_name: &str, env: &[(&str, String)]) -> std::process::Child {
    let exe = std::env::current_exe().expect("current_exe");
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--exact").arg(test_name)
        .arg("--nocapture")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.spawn().expect("spawn child test process")
}

fn read_vm_hwm_kib(pid: u32) -> Option<u64> {
    let txt = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in txt.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            return rest.trim().trim_end_matches(" kB").trim().parse().ok();
        }
    }
    None
}

#[allow(dead_code)]
struct RssSampler {
    peak_kib: u64,
    samples: usize,
}

/// 在子进程存活期间以 10ms 周期读取 `/proc/<pid>/status` 的 VmHWM。
/// 返回峰值(KiB)与样本数;父进程自身内存不参与测量。
fn sample_child_rss(child: &mut std::process::Child, stop: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> RssSampler {
    let pid = child.id();
    let mut peak = 0u64;
    let mut n = 0usize;
    while !stop.load(Ordering::SeqCst) {
        if let Some(v) = read_vm_hwm_kib(pid) {
            peak = peak.max(v);
            n += 1;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(v) = read_vm_hwm_kib(pid) {
        peak = peak.max(v);
        n += 1;
    }
    RssSampler { peak_kib: peak, samples: n }
}

fn write_lines(path: &Path, lines: &[String]) {
    let f = File::create(path).expect("create file");
    let mut w = BufWriter::new(f);
    for l in lines {
        writeln!(w, "{l}").expect("write line");
    }
    w.flush().expect("flush");
}

fn read_lines(path: &Path) -> Vec<String> {
    let f = File::open(path).unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
    BufReader::new(f).lines().map(|l| l.expect("read line")).collect()
}

/// 字符串字面量转义:spec/v1/sql.md §1 词法「`''` 转义」——正文里的每个 `'`
/// 必须加倍,否则载荷会提前闭合字面量。与 `tests/v1_recovery.rs:148` 一致。
fn sql_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn fmt_i64(v: i64) -> String {
    v.to_string()
}

// ===========================================================================
// 统计/查询小工具(只用公开 API)
// ===========================================================================

#[allow(dead_code)]
fn run(db: &Database, sql: &str) -> Result<Outcome, DbError> {
    let mut s = db.session()?;
    s.execute(sql)
}

/// 复用同一会话执行(测试内部辅助;不进入被测产品路径断言)。
fn exec(s: &mut geekdb::v1::Session, sql: &str) -> Result<Outcome, DbError> {
    s.execute(sql)
}

fn must_exec(s: &mut geekdb::v1::Session, sql: &str) -> Outcome {
    match s.execute(sql) {
        Ok(o) => o,
        Err(e) => panic!("SQL failed: {sql}\nerror: {e:?}"),
    }
}

#[allow(dead_code)]
fn select_rows(s: &mut geekdb::v1::Session, sql: &str) -> Result<(Vec<Row>, ExecStats), DbError> {
    let mut rows = s.query(sql)?;
    let mut out = Vec::new();
    while let Some(r) = rows.next() {
        out.push(r?);
    }
    let st = rows.stats();
    Ok((out, st))
}

fn must_select(s: &mut geekdb::v1::Session, sql: &str) -> (Vec<Row>, ExecStats) {
    match select_rows(s, &sql) {
        Ok(v) => v,
        Err(e) => panic!("SELECT failed: {sql}\nerror: {e:?}"),
    }
}

/// 单值查询(第一行第一列)。
/// 会话内标量(BigInt),用于事务中段的可见性检查。
fn scalar_in(s: &mut geekdb::v1::Session, sql: &str) -> i64 {
    match scalar(s, sql) {
        Value::BigInt(v) => v,
        other => panic!("expected BIGINT scalar, got {other:?}"),
    }
}

fn scalar(s: &mut geekdb::v1::Session, sql: &str) -> Value {
    let (rows, _) = must_select(s, sql);
    assert_eq!(rows.len(), 1, "expected exactly one row for: {sql}");
    rows[0][0].clone()
}

#[allow(dead_code)]
fn explain_of(s: &mut geekdb::v1::Session, sql: &str) -> String {
    let o = must_exec(s, &format!("EXPLAIN {sql}"));
    o.explain.expect("EXPLAIN output present")
}

#[allow(dead_code)]
fn outcome_affected(o: &Outcome) -> u64 {
    o.affected
}

/// 产品公开结果类型别名:`Session::execute` 返回 `ExecOutcome`。
#[allow(dead_code)]
type Outcome = geekdb::v1::ExecOutcome;

// ===========================================================================
// R01 — 超出内存的数据集 + 有界缓冲池(真实子进程 RSS 测量)
// ===========================================================================
//
// 规格依据:PRODUCT_REQUIREMENTS_V1 §R01 + DEVELOPMENT_PLAN R01 场景 1–3:
//   * 用户数据 ≥ 256 MiB,buffer_pool_bytes = 8 MiB(数据 ≥ 32× 缓冲池);
//   * 分批插入全部成功,数据完整无静默丢失;
//   * 主键 ORDER BY + LIMIT 参数化 keyset 分页扫描全部页可读,逐行 payload
//     长度/校验和正确;
//   * 数据库子进程峰值 RSS < 128 MiB(131072 KiB);
//   * 重启(新进程)后重新分页校验全部行。
//
// 测量:SQL 批次由测试父进程生成到临时文件;被测子进程流式读取,每提交
// 一批向父进程 ack,父进程写 "GO" 才继续(批量推进由外部可观测)。RSS 只读
// /proc/<child>/status:VmHWM,父进程/框架内存不计入。

#[allow(dead_code)]
struct ChildRun {
    batches: u64,
    inserted: u64,
    scanned: u64,
    checksum: u64,
    pages: u64,
    max_pages_read: u64,
    total_pages_read: u64,
    peak_rss_kib: u64,
    samples: usize,
    self_reported_kib: u64,
    status: Option<std::process::ExitStatus>,
    stdout: String,
    stderr: String,
}

/// 启动真实子进程运行本文件的 `acc_bulk_child`,10ms 采样 VmHWM,解析进度协议。
fn run_bulk_child(mode: &str, run: &Path, db_dir: &Path, batch_file: &Path, table: &str, expect_rows: u64, pool: usize, seed: u64, plen: usize) -> ChildRun {
    let mut child = spawn_child(
        "acc_bulk_child",
        &[
            ("GEEKDB_ACC_MODE", mode.to_string()),
            ("GEEKDB_ACC_DB", db_dir.display().to_string()),
            ("GEEKDB_ACC_BATCH_FILE", batch_file.display().to_string()),
            ("GEEKDB_ACC_TABLE", table.to_string()),
            ("GEEKDB_ACC_EXPECT_ROWS", expect_rows.to_string()),
            ("GEEKDB_ACC_POOL", pool.to_string()),
            ("GEEKDB_ACC_SEED", seed.to_string()),
            ("GEEKDB_ACC_PLEN", plen.to_string()),
        ],
    );
    let _ = run;
    let pid = child.id();
    let mut stdin = child.stdin.take().expect("child stdin");
    let stdout = child.stdout.take().expect("child stdout");
    let mut stderr = child.stderr.take().expect("child stderr");

    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let peak = std::sync::Arc::new(AtomicU64::new(0));
    let counted = std::sync::Arc::new(AtomicU64::new(0));
    let (s_stop, s_peak, s_count) = (stop.clone(), peak.clone(), counted.clone());
    let sampler = std::thread::spawn(move || {
        while !s_stop.load(Ordering::SeqCst) {
            if let Some(v) = read_vm_hwm_kib(pid) {
                s_peak.fetch_max(v, Ordering::SeqCst);
                s_count.fetch_add(1, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });

    let mut out = String::new();
    let mut acc = ChildRun {
        batches: 0,
        inserted: 0,
        scanned: 0,
        checksum: 0,
        pages: 0,
        max_pages_read: 0,
        total_pages_read: 0,
        peak_rss_kib: 0,
        samples: 0,
        self_reported_kib: 0,
        status: None,
        stdout: String::new(),
        stderr: String::new(),
    };
    let mut checkpointed_at: Option<u64> = None;
    for line in BufReader::new(stdout).lines() {
        let line = line.expect("child stdout line");
        out.push_str(&line);
        out.push('\n');
        if let Some(r) = line.strip_prefix("ACC-BATCH ") {
            let mut it = r.split_whitespace();
            let no: u64 = it.next().unwrap().parse().unwrap();
            let rows: u64 = it.next().unwrap().parse().unwrap();
            let hwm: u64 = it.next().unwrap().parse().unwrap();
            assert_eq!(no, acc.batches + 1, "child batch numbering broke: {out}");
            assert!(rows >= acc.inserted, "child inserted count went backwards");
            acc.batches = no;
            acc.inserted = rows;
            acc.self_reported_kib = acc.self_reported_kib.max(hwm);
            writeln!(stdin, "GO").expect("write GO");
            stdin.flush().expect("flush GO");
        } else if let Some(r) = line.strip_prefix("ACC-CHECKPOINT ") {
            checkpointed_at = r.split_whitespace().next().unwrap().parse().ok();
        } else if let Some(r) = line.strip_prefix("ACC-SCAN ") {
            let mut it = r.split_whitespace();
            acc.scanned = it.next().unwrap().parse().unwrap();
            acc.checksum = it.next().unwrap().parse().unwrap();
            acc.pages = it.next().unwrap().parse().unwrap();
            acc.max_pages_read = it.next().unwrap().parse().unwrap();
            acc.total_pages_read = it.next().unwrap().parse().unwrap();
            acc.self_reported_kib = acc.self_reported_kib.max(it.next().unwrap().parse().unwrap());
        } else if let Some(r) = line.strip_prefix("ACC-LOADED ") {
            let mut it = r.split_whitespace();
            let b: u64 = it.next().unwrap().parse().unwrap();
            let rows: u64 = it.next().unwrap().parse().unwrap();
            assert_eq!(b, acc.batches, "child reported {b} batches, parent saw {}", acc.batches);
            assert_eq!(rows, acc.inserted, "child reported {rows} rows, parent saw {}", acc.inserted);
        }
    }
    let mut err = String::new();
    stderr.read_to_string(&mut err).ok();
    let status = child.wait().expect("wait child");
    stop.store(true, Ordering::SeqCst);
    sampler.join().expect("join sampler");
    drop(stdin);

    acc.peak_rss_kib = peak.load(Ordering::SeqCst).max(acc.self_reported_kib);
    acc.samples = counted.load(Ordering::SeqCst) as usize;
    acc.status = Some(status);
    acc.stdout = out;
    acc.stderr = err;
    let _ = checkpointed_at;
    acc
}

/// 子进程主体:load = 建表 + 流式分批插入 + keyset 分页扫描;scan = 重新打开后
/// 只做分页扫描(独立进程,验证重启一致性)。
fn acc_bulk_child_body() {
    let mode = std::env::var("GEEKDB_ACC_MODE").unwrap_or_default();
    if mode != "load" && mode != "scan" {
        return; // 正常测试运行:本函数直接通过,不作为用例逻辑。
    }
    let dir = PathBuf::from(std::env::var("GEEKDB_ACC_DB").expect("GEEKDB_ACC_DB"));
    let batch_file = PathBuf::from(std::env::var("GEEKDB_ACC_BATCH_FILE").expect("GEEKDB_ACC_BATCH_FILE"));
    let table = std::env::var("GEEKDB_ACC_TABLE").unwrap_or_else(|_| "F_BULK".into());
    let expect_rows: u64 = std::env::var("GEEKDB_ACC_EXPECT_ROWS").expect("rows").parse().unwrap();
    let pool_bytes: usize = std::env::var("GEEKDB_ACC_POOL").unwrap_or_else(|_| R01_BUFFER_POOL_BYTES.to_string()).parse().unwrap();
    let seed: u64 = std::env::var("GEEKDB_ACC_SEED").unwrap_or_else(|_| R01_SEED.to_string()).parse().unwrap();
    let plen: usize = std::env::var("GEEKDB_ACC_PLEN").unwrap_or_else(|_| R01_PAYLOAD_LEN.to_string()).parse().unwrap();

    let mut db = Database::open_with_config(
        &dir,
        Config {
            buffer_pool_bytes: pool_bytes,
            ..Default::default()
        },
    )
    .expect("child: open v1 database");
    let mut s = db.session().expect("child: session");

    if mode == "load" {
        must_exec(
            &mut s,
            &format!("CREATE TABLE {table} (id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)"),
        );
        let mut reader = BufReader::new(File::open(&batch_file).expect("child: open batch file"));
        let mut line = String::new();
        let mut batch_no = 0u64;
        let mut inserted = 0u64;
        loop {
            line.clear();
            if reader.read_line(&mut line).expect("child: read batch") == 0 {
                break;
            }
            let sql = line.trim_end();
            match s.execute(sql) {
                Ok(o) => inserted += o.affected,
                Err(e) => panic!("child: batch {batch_no} failed after {inserted} rows: {e:?}"),
            }
            batch_no += 1;
            println!(
                "ACC-BATCH {batch_no} {inserted} {}",
                read_vm_hwm_kib(std::process::id()).unwrap_or(0)
            );
            std::io::stdout().flush().unwrap();
            let mut gate = String::new();
            if std::io::stdin().read_line(&mut gate).unwrap_or(0) == 0 {
                panic!("child: parent closed the batch gate at batch {batch_no}");
            }
        }
        println!("ACC-LOADED {batch_no} {inserted}");
        std::io::stdout().flush().unwrap();
        assert_eq!(inserted, expect_rows, "child: autocommit batch rows mismatch");
    }

    // keyset 分页扫描(参数化 WHERE pk > ? ORDER BY pk LIMIT n),逐行校验 payload。
    let mut scanned = 0u64;
    let mut checksum: u64 = 0xcbf2_9ce4_8422_2325;
    let mut pages = 0u64;
    let mut max_pages_read = 0u64;
    let mut total_pages_read = 0u64;
    let mut cursor = 0i64;
    loop {
        let mut st = s
            .prepare(&format!(
                "SELECT id, payload FROM {table} WHERE id > ? ORDER BY id LIMIT {page_rows}",
                page_rows = R01_KEYSET_PAGE_ROWS
            ))
            .expect("child: prepare keyset page");
        st.bind(&[Value::BigInt(cursor)]).expect("child: bind cursor");
        let mut rows = st.query(&mut s).expect("child: keyset page query");
        let mut got = 0u64;
        let mut last = cursor;
        while let Some(row) = rows.next() {
            let row = row.expect("child: scan row");
            let id = match &row[0] {
                Value::BigInt(v) => *v,
                other => panic!("child: non-bigint primary key {other:?}"),
            };
            let payload = match &row[1] {
                Value::Text(t) => t.clone(),
                other => panic!("child: non-text payload {other:?}"),
            };
            let want = row_payload(seed, id as u64, plen);
            if payload != want {
                panic!(
                    "child: payload mismatch at id {id} (len {} != {})",
                    payload.len(),
                    want.len()
                );
            }
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in payload.as_bytes() {
                h ^= *b as u64;
                h = h.wrapping_mul(0x1000_0000_01b3);
            }
            checksum = checksum.wrapping_mul(1000003) ^ h;
            last = id;
            got += 1;
        }
        let st_stats = rows.stats();
        total_pages_read += st_stats.pages_read;
        max_pages_read = max_pages_read.max(st_stats.pages_read);
        drop(rows);
        pages += 1;
        scanned += got;
        if got == 0 {
            break;
        }
        assert!(last > cursor, "child: keyset paging did not advance ({cursor} -> {last})");
        cursor = last;
    }
    println!(
        "ACC-SCAN {scanned} {checksum} {pages} {max_pages_read} {total_pages_read} {}",
        read_vm_hwm_kib(std::process::id()).unwrap_or(0)
    );
    std::io::stdout().flush().unwrap();
    assert_eq!(scanned, expect_rows, "child: paged scan row count mismatch");
    drop(s);
    drop(db);
}

#[test]
fn acc_bulk_child() {
    acc_bulk_child_body();
}

#[test]
fn r01_larger_than_memory_bounded_buffer_pool() {
    let user_payload = R01_ROWS * R01_PAYLOAD_LEN as u64;
    assert!(
        user_payload >= R01_MIN_USER_PAYLOAD_BYTES,
        "R01 requires >= {} bytes of user data, plan generates {user_payload}",
        R01_MIN_USER_PAYLOAD_BYTES
    );
    assert_eq!(R01_BUFFER_POOL_BYTES, 8 * 1024 * 1024, "R01 fixes an 8 MiB buffer pool");
    assert!(
        user_payload as f64 / R01_BUFFER_POOL_BYTES as f64 >= 32.0,
        "R01 data must be at least 32x the buffer pool"
    );

    let run = temp_dir("r01");
    let db_dir = run.join("db");
    fs::create_dir_all(&db_dir).unwrap();
    let batch_file = run.join("r01_batches.sql");

    // --- 1. 父进程生成 SQL 批次 + 独立期望校验和。
    let mut lines: Vec<String> = Vec::new();
    let mut expected_checksum: u64 = 0xcbf2_9ce4_8422_2325;
    let mut batch = String::new();
    let mut batch_rows = 0u64;
    for id in 1..=R01_ROWS {
        let payload = row_payload(R01_SEED, id, R01_PAYLOAD_LEN);
        assert_eq!(payload.len(), R01_PAYLOAD_LEN, "generated payload length drift");
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in payload.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        expected_checksum = expected_checksum.wrapping_mul(1000003) ^ h;
        if batch_rows == 0 {
            batch.clear();
            batch.push_str("INSERT INTO F_BULK (id, grp, payload) VALUES ");
        } else {
            batch.push_str(", ");
        }
        batch.push_str(&format!("({}, {}, {})", id, id % 977, sql_quote(&payload)));
        batch_rows += 1;
        if batch_rows == R01_BATCH_ROWS {
            batch.push(';');
            lines.push(std::mem::take(&mut batch));
            batch_rows = 0;
        }
    }
    if batch_rows > 0 {
        batch.push(';');
        lines.push(batch);
    }
    let expected_batches = (R01_ROWS + R01_BATCH_ROWS - 1) / R01_BATCH_ROWS;
    assert_eq!(lines.len() as u64, expected_batches);
    write_lines(&batch_file, &lines);
    drop(lines);
    let sql_bytes = fs::metadata(&batch_file).map(|m| m.len()).unwrap_or(0);
    println!("EVIDENCE R01 generated sql_file={sql_bytes} bytes payload={user_payload} bytes batches={expected_batches}");

    // --- 2. 子进程:分批插入 + keyset 分页扫描。
    let load = run_bulk_child("load", &run, &db_dir, &batch_file, "F_BULK", R01_ROWS, R01_BUFFER_POOL_BYTES, R01_SEED, R01_PAYLOAD_LEN);
    let load_status = load.status.expect("R01 load subprocess did not exit");
    assert!(
        load_status.success(),
        "R01 load subprocess failed status={load_status:?}\nstdout:{}\nstderr:{}",
        load.stdout, load.stderr
    );
    assert_eq!(
        load.batches, expected_batches,
        "R01 committed batch count mismatch; child stdout:\n{}",
        load.stdout
    );
    assert_eq!(
        load.inserted, R01_ROWS,
        "R01 inserted rows {} != {} (silent row loss?)",
        load.inserted, R01_ROWS
    );
    assert_eq!(
        load.scanned, R01_ROWS,
        "R01 keyset paged scan returned {} rows, expected {}",
        load.scanned, R01_ROWS
    );
    assert_eq!(
        load.checksum, expected_checksum,
        "R01 in-process paged scan payload checksum mismatch"
    );
    assert!(
        load.pages > R01_ROWS / (R01_KEYSET_PAGE_ROWS as u64),
        "R01 expected more than {} keyset pages, got {}",
        R01_ROWS / (R01_KEYSET_PAGE_ROWS as u64),
        load.pages
    );

    // --- 3. 新进程重新打开数据库并分页校验全部行(重启持久化)。
    let reopen = run_bulk_child("scan", &run, &db_dir, &batch_file, "F_BULK", R01_ROWS, R01_BUFFER_POOL_BYTES, R01_SEED, R01_PAYLOAD_LEN);
    let reopen_status = reopen.status.expect("R01 reopen subprocess did not exit");
    assert!(
        reopen_status.success(),
        "R01 reopen subprocess failed status={reopen_status:?}\nstdout:{}\nstderr:{}",
        reopen.stdout, reopen.stderr
    );
    assert_eq!(reopen.scanned, R01_ROWS, "R01 reopened row count mismatch");
    assert_eq!(reopen.checksum, expected_checksum, "R01 reopened checksum mismatch — data not durable");

    // --- 4. 资源阈值:子进程峰值 RSS < 128 MiB,且采样确实发生。
    let data_bytes = fs::metadata(db_dir.join("data.gdb")).map(|m| m.len()).unwrap_or(0);
    let wal = WalView::load(&db_dir);
    println!(
        "EVIDENCE R01 rows={} user_payload={} data.gdb={} wal_segments={} wal_total={} pool={}MiB batches={} keyset_pages={} max_pages_read_per_page={} total_pages_read={} peak_rss_kib={} (limit {} KiB, ratio {:.2}) samples={} child_self_reported_kib={}",
        R01_ROWS,
        user_payload,
        data_bytes,
        wal.segments.len(),
        wal.total_bytes(),
        R01_BUFFER_POOL_BYTES / (1024 * 1024),
        load.batches,
        load.pages,
        load.max_pages_read,
        load.total_pages_read,
        load.peak_rss_kib,
        R01_MAX_RSS_KIB,
        load.peak_rss_kib as f64 / R01_MAX_RSS_KIB as f64,
        load.samples,
        load.self_reported_kib
    );
    assert!(
        load.samples >= 20,
        "R01 RSS sampler collected only {} samples (<20): measurement not trustworthy",
        load.samples
    );
    assert!(
        load.peak_rss_kib < R01_MAX_RSS_KIB,
        "R01: database subprocess peak RSS {} KiB >= 128 MiB ({} samples, self-reported {} KiB) while \
         loading {} bytes of user data with a {} MiB buffer pool\nstdout:{}",
        load.peak_rss_kib,
        load.samples,
        load.self_reported_kib,
        user_payload,
        R01_BUFFER_POOL_BYTES / (1024 * 1024),
        load.stdout
    );
    assert!(
        reopen.peak_rss_kib < R01_MAX_RSS_KIB,
        "R01: reopened subprocess peak RSS {} KiB >= 128 MiB",
        reopen.peak_rss_kib
    );
    assert!(
        data_bytes >= R01_MIN_USER_PAYLOAD_BYTES / 2,
        "R01: data.gdb is only {data_bytes} bytes for {user_payload} bytes of user payload"
    );

    let _ = fs::remove_dir_all(&run);
}

#[allow(dead_code)]
const MiB: u64 = 1024 * 1024;

// ===========================================================================
// 独立 B+Tree 结构审计(冻结格式 storage-format.md §3.3/§3.4/§3.5/§6)
// ===========================================================================

#[allow(dead_code)]
struct TreeAudit {
    root: u32,
    height: usize,
    leaves: Vec<u32>,
    internals: Vec<u32>,
    cells: usize,
    pages: BTreeSet<u32>,
    leaf_min: Option<i64>,
    leaf_max: Option<i64>,
    stats: AuditStats,
}

/// 递归审计一棵持久 B+Tree(冻结格式 storage-format.md §3.3/§3.4/§6):
/// 页校验和 + 类型、叶子键严格升序、查找范围正确(cell i 覆盖 [k_{i-1}, k_i),
/// rightmost_child 覆盖 [k_last, upper))、叶子同深度、right_sibling 链表与树
/// 遍历集合一致且全局升序。`strict_separator` 断言冻结契约“分隔键 = 右子树最小
/// 键的拷贝”:只分裂未合并的新树必须满足;删除/合并后允许漂移,但查找范围必须
/// 始终成立。返回 (统计, 违规列表)。
#[allow(dead_code)]
fn audit_tree(disk: &mut DiskFile, root: u32, label: &str) -> (TreeAudit, Vec<String>) {
    audit_tree_strict(disk, root, label, false)
}

#[derive(Debug, Default, Clone, Copy)]
#[allow(dead_code)]
struct AuditStats {
    separators_total: usize,
    separators_fresh: usize,
}

#[allow(dead_code)]
fn audit_tree_strict(
    disk: &mut DiskFile,
    root: u32,
    label: &str,
    strict_separator: bool,
) -> (TreeAudit, Vec<String>) {
    let mut v = Vec::new();
    let mut leaves = Vec::new();
    let mut internals = Vec::new();
    let mut pages: BTreeSet<u32> = BTreeSet::new();
    let mut cells = 0usize;
    let mut leaf_depths: BTreeMap<u32, usize> = BTreeMap::new();
    let mut stats = AuditStats::default();

    let span = audit_walk(
        disk, root, 1, &None, &None, &mut leaves, &mut internals, &mut pages, &mut cells,
        &mut leaf_depths, &mut stats, strict_separator, label, &mut v,
    );
    if leaves.is_empty() {
        v.push(format!("{label}: no leaf page reachable from root {root}"));
    }
    let mut dset: BTreeSet<usize> = BTreeSet::new();
    for d in leaf_depths.values() {
        dset.insert(*d);
    }
    if dset.len() > 1 {
        v.push(format!("{label}: tree is not balanced, leaf depths {dset:?}"));
    }

    // 同层链表:必须覆盖树里全部叶子,顺序全局升序,并且与 DFS 的最小/最大键一致。
    let chain = follow_leaf_chain(disk, root, label, &mut v);
    if !chain.is_empty() && !leaves.is_empty() {
        let mut a = chain.clone();
        let mut b = leaves.clone();
        a.sort();
        b.sort();
        if a != b {
            v.push(format!(
                "{label}: right_sibling chain covers {} pages, tree walk covers {} pages (set mismatch)",
                chain.len(),
                leaves.len()
            ));
        }
        let mut cur = *leaves.first().unwrap();
        let mut prev_last: Option<Vec<u8>> = None;
        let mut guard = 0usize;
        while cur != 0 && guard < 300_000 {
            guard += 1;
            let cs = match disk.leaf_cells(cur) {
                Ok(c) => c,
                Err(e) => {
                    v.push(format!("{label}: leaf {cur} unreadable while walking the chain: {e:?}"));
                    break;
                }
            };
            if let (Some(first), Some(last)) = (cs.first(), cs.last()) {
                if let Some(p) = &prev_last {
                    let x = decode_key(p).unwrap_or_default();
                    let y = decode_key(&first.key).unwrap_or_default();
                    if kv_cmp(&x, &y) != std::cmp::Ordering::Less {
                        v.push(format!("{label}: leaf chain not globally ascending: {x:?} -> {y:?}"));
                    }
                }
                prev_last = Some(last.key.clone());
            }
            cur = disk.leaf_right_sibling(cur).unwrap_or(0);
        }
    }

    let (leaf_min, leaf_max) = leaf_key_bounds(disk, &leaves);
    if let Some((f, l)) = &span {
        if leaves_min_key(disk, &leaves).as_ref() != Some(f) || leaves_max_key(disk, &leaves).as_ref() != Some(l) {
            v.push(format!("{label}: root span does not match the extreme leaf keys"));
        }
    }
    (
        TreeAudit {
            root,
            height: *leaf_depths.values().max().unwrap_or(&1),
            leaves,
            internals,
            cells,
            pages,
            leaf_min,
            leaf_max,
            stats,
        },
        v,
    )
}

fn leaf_key_bounds(disk: &mut DiskFile, leaves: &[u32]) -> (Option<i64>, Option<i64>) {
    let mut mn = None;
    let mut mx = None;
    for p in leaves {
        if let Ok(cs) = disk.leaf_cells(*p) {
            for c in &cs {
                if let Some(Kv::Int(v)) = decode_key(&c.key).ok().and_then(|k| k.into_iter().next()) {
                    mn = Some(mn.map_or(v, |m: i64| m.min(v)));
                    mx = Some(mx.map_or(v, |m: i64| m.max(v)));
                }
            }
        }
    }
    (mn, mx)
}

fn leaves_min_key(disk: &mut DiskFile, leaves: &[u32]) -> Option<Vec<u8>> {
    let mut best: Option<Vec<u8>> = None;
    for p in leaves {
        if let Ok(cs) = disk.leaf_cells(*p) {
            if let Some(c) = cs.first() {
                let k = decode_key(&c.key).ok()?;
                let is_less = match &best {
                    None => true,
                    Some(b) => kv_cmp(&k, &decode_key(b).ok()?) == std::cmp::Ordering::Less,
                };
                if is_less {
                    best = Some(c.key.clone());
                }
            }
        }
    }
    best
}

fn leaves_max_key(disk: &mut DiskFile, leaves: &[u32]) -> Option<Vec<u8>> {
    let mut best: Option<Vec<u8>> = None;
    for p in leaves {
        if let Ok(cs) = disk.leaf_cells(*p) {
            if let Some(c) = cs.last() {
                let k = decode_key(&c.key).ok()?;
                let is_greater = match &best {
                    None => true,
                    Some(b) => kv_cmp(&k, &decode_key(b).ok()?) == std::cmp::Ordering::Greater,
                };
                if is_greater {
                    best = Some(c.key.clone());
                }
            }
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn audit_walk(
    disk: &mut DiskFile,
    id: u32,
    depth: usize,
    lower: &Option<Vec<u8>>,
    upper: &Option<Vec<u8>>,
    leaves: &mut Vec<u32>,
    internals: &mut Vec<u32>,
    pages: &mut BTreeSet<u32>,
    cells: &mut usize,
    leaf_depths: &mut BTreeMap<u32, usize>,
    stats: &mut AuditStats,
    strict_separator: bool,
    label: &str,
    v: &mut Vec<String>,
) -> Option<(Vec<u8>, Vec<u8>)> {
    if !pages.insert(id) {
        v.push(format!("{label}: page {id} is reachable more than once (shared child or cycle)"));
        return None;
    }
    let lo: Option<Vec<u8>> = lower.clone();
    let up: Option<Vec<u8>> = upper.clone();
    if let Some(b) = &lo {
        if decode_key(b).is_err() {
            return None;
        }
    }
    if let Some(b) = &up {
        if decode_key(b).is_err() {
            return None;
        }
    }
    if let Ok(cs) = disk.leaf_cells(id) {
        leaves.push(id);
        leaf_depths.insert(id, depth);
        *cells += cs.len();
        if cs.is_empty() {
            v.push(format!("{label}: leaf {id} is empty (v1 keeps no empty leaf except a bare root)"));
            return None;
        }
        for w in cs.windows(2) {
            let a = decode_key(&w[0].key).unwrap_or_default();
            let b = decode_key(&w[1].key).unwrap_or_default();
            if kv_cmp(&a, &b) != std::cmp::Ordering::Less {
                v.push(format!("{label}: leaf {id} cells not strictly ascending near {a:?}"));
            }
        }
        for c in &cs {
            let k = match decode_key(&c.key) {
                Ok(k) => k,
                Err(e) => {
                    v.push(format!("{label}: leaf {id}: {e}"));
                    return None;
                }
            };
            if let Some(b) = &lo {
                if kv_cmp(&k, &decode_key(b).ok()?) == std::cmp::Ordering::Less {
                    v.push(format!("{label}: leaf {id} key {k:?} is below its lower bound {:?}", decode_key(b).unwrap_or_default()));
                }
            }
            if let Some(b) = &up {
                if kv_cmp(&k, &decode_key(b).ok()?) != std::cmp::Ordering::Less {
                    v.push(format!("{label}: leaf {id} key {k:?} is not below its upper bound {:?}", decode_key(b).unwrap_or_default()));
                }
            }
        }
        return Some((cs.first()?.key.clone(), cs.last()?.key.clone()));
    }

    let (ics, rightmost) = match disk.internal_cells(id) {
        Ok(x) => x,
        Err(e) => {
            v.push(format!("{label}: page {id} is neither a valid leaf nor a valid internal page: {e:?}"));
            return None;
        }
    };
    internals.push(id);
    if ics.is_empty() {
        v.push(format!("{label}: internal {id} has no separator cells"));
        return None;
    }
    for w in ics.windows(2) {
        let a = decode_key(&w[0].key).unwrap_or_default();
        let b = decode_key(&w[1].key).unwrap_or_default();
        if kv_cmp(&a, &b) != std::cmp::Ordering::Less {
            v.push(format!("{label}: internal {id} separators not ascending: {a:?} -> {b:?}"));
        }
    }
    let mut first_min = None;
    let mut last_max = None;
    for (i, c) in ics.iter().enumerate() {
        let child_lower = if i == 0 { lo.clone() } else { Some(ics[i - 1].key.clone()) };
        let child_upper = Some(c.key.clone());
        let sub = audit_walk(
            disk, c.child, depth + 1, &child_lower, &child_upper, leaves, internals, pages, cells,
            leaf_depths, stats, strict_separator, label, v,
        );
        let (smin, smax) = sub?;
        if first_min.is_none() {
            first_min = Some(smin);
        }
        last_max = Some(smax);

        if strict_separator {
            let next_child = if i + 1 < ics.len() { ics[i + 1].child } else { rightmost };
            stats.separators_total += 1;
            match subtree_min_key(disk, next_child) {
                Some(nmin) if nmin == c.key => stats.separators_fresh += 1,
                Some(nmin) => v.push(format!(
                    "{label}: internal {id} separator {:?} != right subtree min {:?}",
                    decode_key(&c.key).unwrap_or_default(),
                    decode_key(&nmin).unwrap_or_default()
                )),
                None => {}
            }
        }
    }
    let r_lower = Some(ics.last()?.key.clone());
    let sub = audit_walk(
        disk, rightmost, depth + 1, &r_lower, &up.clone(), leaves, internals, pages, cells,
        leaf_depths, stats, strict_separator, label, v,
    );
    match sub {
        Some((smin, smax)) => {
            if first_min.is_none() {
                first_min = Some(smin);
            }
            last_max = Some(smax);
            Some((first_min?, last_max?))
        }
        None => None,
    }
}

/// 子树最小键:沿最左路径下降(只读,不修改遍历状态)。
fn subtree_min_key(disk: &mut DiskFile, id: u32) -> Option<Vec<u8>> {
    let mut cur = id;
    for _ in 0..64 {
        if let Ok(cs) = disk.leaf_cells(cur) {
            return cs.first().map(|c| c.key.clone());
        }
        let (ics, _) = disk.internal_cells(cur).ok()?;
        cur = ics.first()?.child;
    }
    None
}

#[allow(dead_code)]
fn follow_leaf_chain(disk: &mut DiskFile, root: u32, label: &str, v: &mut Vec<String>) -> Vec<u32> {
    let mut cur = root;
    for guard in 0..64usize {
        let _ = guard;
        match disk.internal_cells(cur) {
            Ok((cs, _)) if !cs.is_empty() => cur = cs[0].child,
            Ok(_) => {
                v.push(format!("{label}: internal page {cur} has no children"));
                return Vec::new();
            }
            Err(_) => break,
        }
    }
    let mut out = Vec::new();
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    let mut id = cur;
    while id != 0 {
        if !seen.insert(id) {
            v.push(format!("{label}: right_sibling chain cycles at page {id}"));
            break;
        }
        out.push(id);
        match disk.leaf_right_sibling(id) {
            Ok(n) => id = n,
            Err(e) => {
                v.push(format!("{label}: invalid leaf page {id} in the chain: {e:?}"));
                break;
            }
        }
        if out.len() > 300_000 {
            v.push(format!("{label}: leaf chain longer than 300k pages"));
            break;
        }
    }
    out
}


/// 从 catalog 树解析 TableDef(row_root + 每个索引的 root)。
#[allow(dead_code)]
#[derive(Debug, Clone)]
struct TableDefDisk {
    name: String,
    row_root: u32,
    indexes: Vec<(String, u32)>,
    pages: BTreeSet<u32>,
}

#[allow(dead_code)]
fn read_catalog(disk: &mut DiskFile, catalog_root: u32) -> Result<Vec<TableDefDisk>, String> {
    let mut out = Vec::new();
    let mut stack = vec![catalog_root];
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    let mut all_pages = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        all_pages.insert(id);
        if let Ok(cs) = disk.leaf_cells(id) {
            for c in &cs {
                let raw = disk.cell_value(c).map_err(|e| format!("{e:?}"))?;
                let text = String::from_utf8_lossy(&raw).into_owned();
                let name = json_string_field(&text, "name").ok_or("TableDef without name")?;
                let row_root = json_number_field(&text, "row_root").ok_or("TableDef without row_root")? as u32;
                let mut indexes = Vec::new();
                if let Some(objs) = json_sub_objects(&text, "indexes") {
                    for o in objs {
                        let iname = json_string_field(&o, "name").unwrap_or_default();
                        let iroot = json_number_field(&o, "root").unwrap_or(0) as u32;
                        indexes.push((iname, iroot));
                    }
                }
                out.push(TableDefDisk { name, row_root, indexes, pages: all_pages.clone() });
            }
        } else if let Ok((cs, right)) = disk.internal_cells(id) {
            for c in cs {
                stack.push(c.child);
            }
            stack.push(right);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn json_number_field(hay: &str, key: &str) -> Option<u64> {
    let pat = format!("\"{key}\":");
    let at = hay.find(&pat)? + pat.len();
    let rest = &hay[at..];
    let end = rest.find(|c: char| !(c.is_ascii_digit())).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn json_string_field(hay: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let at = hay.find(&pat)? + pat.len();
    let rest = &hay[at..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// 抽取 `"key":[ {..}, {..} ]` 里的子对象文本(花括号配平)。
fn json_sub_objects(hay: &str, key: &str) -> Option<Vec<String>> {
    let pat = format!("\"{key}\":[");
    let at = hay.find(&pat)? + pat.len();
    let rest = &hay[at..];
    let close = matching_bracket(rest, b'[', b']')?;
    let inner = &rest[..close];
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = None;
    for (i, ch) in inner.char_indices() {
        match ch {
            '{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(s) = start {
                        out.push(inner[s..=i].to_string());
                    }
                    start = None;
                }
            }
            _ => {}
        }
    }
    Some(out)
}

fn matching_bracket(s: &str, open: u8, close: u8) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 1usize;
    for (i, &c) in b.iter().enumerate() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

// ===========================================================================
// R02 — 磁盘持久 B+Tree:索引维护、页分裂、freelist 复用、重启一致性
// ===========================================================================
//
// 规格依据:PRODUCT_REQUIREMENTS_V1 §R02、DEVELOPMENT_PLAN R02 场景 1–6、
// acceptance-map R02(100k 行,1000 次主键点查 pages_read < 全表扫描 5%)。
// 表结构与 §1.3 的 F_BTREE 一致。

#[allow(dead_code)]
fn r02_payload(id: u64) -> String {
    let len = 40 + ((id.wrapping_mul(2_654_435_761) >> 13) % 2200) as usize;
    row_payload(R02_SEED, id, len)
}

#[test]
fn r02_persistent_btree_indexes_and_reuse() {
    let dir = temp_dir("r02");
    let db = Database::open_with_config(&dir, v1_config(8 * 1024 * 1024)).expect("open r02 db");
    let mut s = db.session().unwrap();
    must_exec(&mut s, "CREATE TABLE F_BTREE (id BIGINT PRIMARY KEY, uniq BIGINT UNIQUE, grp BIGINT, payload TEXT)");
    must_exec(&mut s, "CREATE INDEX idx_grp ON F_BTREE (grp)");

    // --- 1. 固定 seed 乱序插入(强制页分裂),分批显式事务。
    let mut ids: Vec<u64> = (1..=R02_ROWS).collect();
    let mut rs = R02_SEED;
    for i in (1..ids.len()).rev() {
        let j = (rng_next(&mut rs) as usize) % (i + 1);
        ids.swap(i, j);
    }
    // 每批 250 行:未提交页不可淘汰,过大的事务会撞上 buffer_pool_bytes 上限
    // (见 r06_* 的可重试 ResourceLimit 场景),这里按产品支持的批量装载。
    let t0 = Instant::now();
    for chunk in ids.chunks(250) {
        s.begin().expect("begin r02 txn");
        for &id in chunk {
            must_exec(
                &mut s,
                &format!(
                    "INSERT INTO F_BTREE VALUES ({}, {}, {}, {})",
                    id,
                    id + 1_000_000,
                    id % 50,
                    sql_quote(&r02_payload(id))
                ),
            );
        }
        s.commit().expect("commit r02 txn");
    }
    println!("EVIDENCE R02 loaded {} rows (shuffled) in {:?}", R02_ROWS, t0.elapsed());
    assert_eq!(scalar(&mut s, "SELECT COUNT(*) FROM F_BTREE"), Value::BigInt(R02_ROWS as i64));

    // --- 2. EXPLAIN 计划形状(主键/唯一/二级索引)。
    let plan_pk = explain_of(&mut s, "SELECT id, payload FROM F_BTREE WHERE id = 4242");
    println!("EVIDENCE R02 explain pk point:\n{plan_pk}");
    assert!(
        plan_pk.contains("IndexScan") && plan_pk.contains("PRIMARY_KEY"),
        "R02: primary-key equality must use IndexScan(PRIMARY_KEY), got:\n{plan_pk}"
    );
    let plan_uniq = explain_of(&mut s, "SELECT id FROM F_BTREE WHERE uniq = 104242");
    println!("EVIDENCE R02 explain unique:\n{plan_uniq}");
    assert!(plan_uniq.contains("IndexScan") && plan_uniq.contains("uniq"), "got:\n{plan_uniq}");
    let plan_sec = explain_of(&mut s, "SELECT id FROM F_BTREE WHERE grp = 7");
    println!("EVIDENCE R02 explain secondary eq:\n{plan_sec}");
    assert!(plan_sec.contains("idx_grp"), "R02: secondary equality must use idx_grp, got:\n{plan_sec}");
    let plan_rng = explain_of(&mut s, "SELECT id FROM F_BTREE WHERE id >= 100 AND id < 200");
    assert!(plan_rng.contains("IndexScan"), "R02: pk range must use an index scan, got:\n{plan_rng}");

    // --- 3. 1000 次固定主键点查:逐行内容校验 + pages_read 阈值。
    let mut lookups: Vec<ExecStats> = Vec::new();
    let mut rs = R02_SEED ^ 0xABCD_EF01;
    for k in 0..R02_POINT_LOOKUPS {
        let id = if k % 2 == 0 { (rng_next(&mut rs) % R02_ROWS) + 1 } else { k * 97 % (R02_ROWS as u64) + 1 };
        let mut ps = s.prepare("SELECT id, uniq, grp, payload FROM F_BTREE WHERE id = ?").unwrap();
        ps.bind(&[Value::BigInt(id as i64)]).unwrap();
        let (stats, n) = {
            let mut rows = ps.query(&mut s).unwrap();
            let mut n = 0usize;
            while let Some(r) = rows.next() {
                let r = r.unwrap();
                assert_eq!(r[0], Value::BigInt(id as i64), "point lookup returned a wrong pk (want {id})");
                assert_eq!(r[1], Value::BigInt((id + 1_000_000) as i64), "uniq column mismatch for {id}");
                assert_eq!(r[2], Value::BigInt((id % 50) as i64), "grp mismatch for {id}");
                let p = match &r[3] {
                    Value::Text(t) => t.clone(),
                    other => panic!("payload type {other:?} for id {id}"),
                };
                assert_eq!(p, r02_payload(id), "payload content mismatch for id {id}");
                n += 1;
            }
            let st = rows.stats();
            drop(rows);
            (st, n)
        };
        assert_eq!(n, 1, "point lookup for id {id} returned {n} rows");
        lookups.push(stats);
    }
    let (full_rows, full_stats) = must_select(&mut s, "SELECT id FROM F_BTREE");
    assert_eq!(full_rows.len(), R02_ROWS as usize, "full scan row count");
    let max_lookup = lookups.iter().map(|x| x.pages_read).max().unwrap();
    let min_lookup = lookups.iter().map(|x| x.pages_read).min().unwrap();
    let sum_lookup: u64 = lookups.iter().map(|x| x.pages_read).sum();
    println!(
        "EVIDENCE R02 {} pk point lookups: pages_read min={min_lookup} max={max_lookup} avg={:.2}, full scan pages_read={}, ratio={:.3}%",
        R02_POINT_LOOKUPS,
        sum_lookup as f64 / R02_POINT_LOOKUPS as f64,
        full_stats.pages_read,
        (max_lookup as f64 / full_stats.pages_read as f64) * 100.0
    );
    assert!(
        max_lookup * 20 < full_stats.pages_read,
        "R02: worst point lookup reads {max_lookup} pages, must be < 5% of the full scan ({} pages)",
        full_stats.pages_read
    );
    assert!(lookups.iter().all(|x| x.rows_returned == 1), "each point lookup must return 1 row");
    assert_eq!(full_stats.rows_visited, R02_ROWS, "full scan must visit every row");

    // --- 4. 二级索引等值/范围扫描 + 重复键值。
    let dup_rows = (1..=R02_ROWS).filter(|i| i % 50 == 7).count();
    let (g_rows, g_stats) = must_select(&mut s, "SELECT id, grp FROM F_BTREE WHERE grp = 7");
    assert_eq!(g_rows.len(), dup_rows, "grp = 7 must return every duplicate");
    assert_eq!(g_stats.rows_returned as usize, dup_rows);
    println!(
        "EVIDENCE R02 secondary equality: {dup_rows} rows, pages_read={}, rows_visited={} (full scan {} pages)",
        g_stats.pages_read,
        g_stats.rows_visited,
        full_stats.pages_read
    );
    assert!(
        g_stats.pages_read < full_stats.pages_read,
        "R02: secondary index equality read {} pages, full scan read {} — index is not narrowing the scan",
        g_stats.pages_read,
        full_stats.pages_read
    );
    let (r_rows, _) = must_select(&mut s, "SELECT id, grp FROM F_BTREE WHERE grp > 10 AND grp < 14");
    let want_range = (1..=R02_ROWS).filter(|i| (11..14).contains(&(i % 50))).count();
    assert_eq!(r_rows.len(), want_range, "grp range row count");
    for row in &r_rows {
        let g = match row[1] {
            Value::BigInt(v) => v,
            ref o => panic!("grp type {o:?}"),
        };
        assert!((11..14).contains(&g), "range scan returned grp {g}");
    }
    let (pk_range, pk_st) = must_select(&mut s, "SELECT id FROM F_BTREE WHERE id >= 500 AND id < 700");
    assert_eq!(pk_range.len(), 200, "primary key range row count");
    println!("EVIDENCE R02 pk range 200 rows: pages_read={} rows_visited={}", pk_st.pages_read, pk_st.rows_visited);
    assert!(pk_st.rows_visited < 400, "pk range must not scan the whole table: visited {}", pk_st.rows_visited);
    let (ordered, _) = must_select(&mut s, "SELECT id FROM F_BTREE WHERE id > 90000 ORDER BY id");
    let ids_out: Vec<i64> = ordered.iter().map(|r| match r[0] { Value::BigInt(v) => v, _ => unreachable!() }).collect();
    assert_eq!(ids_out.first().copied(), Some(90001), "ordered range scan start");
    assert_eq!(ids_out.len(), (R02_ROWS - 90000) as usize, "ordered range scan length");
    assert!(ids_out.windows(2).all(|w| w[0] < w[1]), "ORDER BY id output must be ascending");

    // --- 5. 唯一约束 + UNIQUE 索引允许重复 NULL。
    let dup_uniq = s.execute("INSERT INTO F_BTREE VALUES (999999, 1000042, 42, 'x')").unwrap_err();
    assert!(matches!(dup_uniq, DbError::UniqueViolation { .. }), "duplicate UNIQUE value must be rejected, got {dup_uniq:?}");
    let dup_pk = s.execute("INSERT INTO F_BTREE VALUES (42, 2000042, 42, 'x')").unwrap_err();
    assert!(matches!(dup_pk, DbError::PrimaryKeyViolation { .. }), "duplicate primary key must be rejected, got {dup_pk:?}");
    must_exec(&mut s, "CREATE TABLE R_NULL (id BIGINT PRIMARY KEY, u BIGINT UNIQUE)");
    must_exec(&mut s, "INSERT INTO R_NULL VALUES (1, NULL)");
    must_exec(&mut s, "INSERT INTO R_NULL VALUES (2, NULL)");
    must_exec(&mut s, "INSERT INTO R_NULL VALUES (3, NULL)");
    let (nulls, _) = must_select(&mut s, "SELECT id FROM R_NULL WHERE u IS NULL");
    assert_eq!(nulls.len(), 3, "UNIQUE index must allow multiple NULLs");
    let dup_after_null = s.execute("INSERT INTO R_NULL VALUES (4, 5)").map(|_| ());
    let _ = dup_after_null;
    assert!(s.execute("INSERT INTO R_NULL VALUES (5, 5)").is_err(), "second non-NULL duplicate must fail");
    let (n2, _) = must_select(&mut s, "SELECT id FROM R_NULL WHERE u = 5");
    assert_eq!(n2.len(), 1, "only the first non-NULL duplicate may exist");

    // --- 6. 删除释放页 + 之后插入复用 freelist。
    db.checkpoint().expect("checkpoint before delete");
    let meta_before = DiskFile::open(&dir.join("data.gdb")).read_meta().expect("meta before delete");

    // 6a. 刚装载完(只分裂、未合并)的树必须严格满足冻结契约:
    //     分隔键 = 右子树最小键的拷贝(storage-format.md §3.3)。
    {
        let mut d = DiskFile::open(&dir.join("data.gdb"));
        let m = d.read_meta().unwrap();
        let tabs = read_catalog(&mut d, m.catalog_root).expect("catalog after load");
        let fdef = tabs.iter().find(|t| t.name == "f_btree").expect("F_BTREE def");
        let (rows, viol) = audit_tree_strict(&mut d, fdef.row_root, "fresh row tree", true);
        assert!(viol.is_empty(), "R02: freshly built row tree violates the frozen B+Tree contract: {viol:?}");
        let (ix, viol2) = audit_tree_strict(
            &mut d,
            fdef.indexes.iter().find(|(n, _)| n == "idx_grp").unwrap().1,
            "fresh idx_grp",
            true,
        );
        assert!(viol2.is_empty(), "R02: freshly built secondary index violates the contract: {viol2:?}");
        println!(
            "EVIDENCE R02 fresh tree: rows pages={} leaves={} cells={} height={} separators_checked={}/{}; \
             idx_grp leaves={} cells={} height={}",
            rows.pages.len(),
            rows.leaves.len(),
            rows.cells,
            rows.height,
            rows.stats.separators_fresh,
            rows.stats.separators_total,
            ix.leaves.len(),
            ix.cells,
            ix.height
        );
        assert_eq!(rows.cells as u64, R02_ROWS, "fresh row tree must hold every inserted key");
        assert_eq!(ix.cells as u64, R02_ROWS, "fresh secondary index must hold every row");
        assert!(rows.height >= 3, "100k shuffled keys must build a multi-level tree, got height {}", rows.height);
    }
    let victims: Vec<u64> = (1..=R02_ROWS).filter(|i| i % 50 == 7).collect();
    // 未提交页不可淘汰,因此按 100 行/事务分批删除(每笔事务仍是一次原子提交)。
    let mut deleted = 0u64;
    for chunk in victims.chunks(100) {
        s.begin().expect("begin delete txn");
        for id in chunk {
            let o = must_exec(&mut s, &format!("DELETE FROM F_BTREE WHERE id = {id}"));
            assert_eq!(o.affected, 1, "delete of id {id} must affect exactly one row");
            deleted += o.affected;
        }
        s.commit().expect("commit delete txn");
    }
    assert_eq!(deleted, victims.len() as u64, "delete must remove every victim row");
    db.checkpoint().expect("checkpoint after delete");
    let mut disk = DiskFile::open(&dir.join("data.gdb"));
    let meta_after = disk.read_meta().expect("meta after delete");
    println!(
        "EVIDENCE R02 deleted {deleted} rows: freelist_count {} -> {}, total_pages {} -> {}",
        meta_before.freelist_count, meta_after.freelist_count, meta_before.total_pages, meta_after.total_pages
    );
    assert!(
        meta_after.freelist_count > meta_before.freelist_count,
        "R02: freed pages must be published to the meta freelist ({} -> {})",
        meta_before.freelist_count,
        meta_after.freelist_count
    );
    let (freed, chain_len) = disk.walk_freelist(&meta_after).expect("freelist chain must be walkable and match meta");
    assert_eq!(chain_len as u32, meta_after.freelist_count, "freelist chain length vs meta count");
    drop(disk);

    let pages_before = fs::metadata(dir.join("data.gdb")).unwrap().len() / PAGE_SIZE as u64;
    s.begin().expect("begin reinsert txn");
    for id in 200_001..=(200_000 + deleted) {
        must_exec(
            &mut s,
            &format!(
                "INSERT INTO F_BTREE VALUES ({}, {}, {}, {})",
                id,
                id + 1_000_000,
                id % 50,
                sql_quote(&r02_payload(id))
            ),
        );
    }
    s.commit().expect("commit reinsert txn");
    let pages_after = fs::metadata(dir.join("data.gdb")).unwrap().len() / PAGE_SIZE as u64;
    assert_eq!(
        scalar(&mut s, "SELECT COUNT(*) FROM F_BTREE"),
        Value::BigInt((R02_ROWS as u64 - deleted + deleted as u64) as i64),
        "row count after delete + reinsert"
    );
    for id in [200_001u64, 200_500, 200_999, 200_000 + deleted] {
        let (r, _) = must_select(&mut s, &format!("SELECT payload FROM F_BTREE WHERE id = {id}"));
        assert_eq!(r.len(), 1, "reinserted id {id} must be visible through the primary key");
        let p = match &r[0][0] {
            Value::Text(t) => t.clone(),
            o => panic!("payload type {o:?} for {id}"),
        };
        assert_eq!(p, r02_payload(id), "reinserted payload mismatch for {id}");
    }
    let want_grp7 = (200_001u64..=(200_000 + deleted)).filter(|i| i % 50 == 7).count();
    let (grp7, _) = must_select(&mut s, "SELECT id FROM F_BTREE WHERE grp = 7");
    assert_eq!(grp7.len(), want_grp7, "grp=7 must be served by the reused index pages");
    db.checkpoint().expect("checkpoint after reinsert");
    let meta_reuse = DiskFile::open(&dir.join("data.gdb")).read_meta().expect("meta after reinsert");
    println!(
        "EVIDENCE R02 reinserted {deleted} rows: file pages {pages_before} -> {pages_after} ({} new), \
         freelist {} -> {} ({} pages consumed from the freelist)",
        pages_after - pages_before,
        meta_after.freelist_count,
        meta_reuse.freelist_count,
        meta_after.freelist_count - meta_reuse.freelist_count
    );
    assert!(
        meta_reuse.freelist_count < meta_after.freelist_count,
        "R02: re-inserting {deleted} rows consumed none of the {} pages on the meta freelist \
         ({} -> {} after checkpoint) — freed pages are never reused",
        meta_after.freelist_count,
        meta_after.freelist_count,
        meta_reuse.freelist_count
    );
    let (freed2, _) = DiskFile::open(&dir.join("data.gdb"))
        .walk_freelist(&meta_reuse)
        .expect("freelist chain must stay walkable after reuse");
    assert_eq!(freed2.len() as u32, meta_reuse.freelist_count, "freelist chain after reuse");

    // 记账不变量(替换此前化简后恒真的断言 —— 旧式子两边消去 (pages_after - pages_before)
    // 只剩 `meta_reuse.freelist_count <= meta_after.freelist_count`,被上面的严格 < 完全覆盖,
    // 没有任何证伪力)。
    //
    // 依据 spec/v1/storage-format.md §3.2:freelist 是 LIFO 栈,“分配弹出表头,释放压入表头”,
    // 只有栈空时才在文件尾追加新页(§4 `allocate_page` 追加,§3.1 `total_pages` 记录已分配页数)。
    // 本阶段只做 INSERT —— B+Tree 插入只会分裂/追加,绝不归还页 —— 所以从“删除后检查点”
    // (total_pages T1 / freelist F1)到“复用后检查点”(T2 / F2)必须满足:
    //     增长页数 G = T2 - T1        本阶段在文件尾追加的页数
    //     消耗页数 C = F1 - F2        从栈上弹出、且真的从链上消失的页数
    //     分配总数 A = G + C,且 C = min(A, F1)
    // ⇒ 确定关系:**G > 0 ⟺ C == F1**(栈没抽干就不得增长文件;一旦增长,删除阶段发布的
    //   空闲页必须已全部用尽)。另外 §3.4/§3.6:编码行 > MAX_INLINE_ROW 的行必须整行进
    //   overflow 链,每行至少独占一个新页,故 A 还有一个由行数推出的下界。
    let growth = meta_reuse.total_pages as i64 - meta_after.total_pages as i64;
    let drained = meta_after.freelist_count as i64 - meta_reuse.freelist_count as i64;
    let fs_growth = pages_after as i64 - pages_before as i64;
    let vanished = freed.iter().filter(|p| !freed2.contains(p)).count() as i64;
    let returned: Vec<u32> = freed2.iter().filter(|p| !freed.contains(*p)).copied().collect();
    let allocations = growth + drained;
    // 行 JSON 形如 `[<id>,<uniq>,<grp>,"<payload>"]`,骨架至少 9 字节(`[`、`]`、两个引号、
    // 三个数字分隔逗号与最小 1 位数字),故 payload.len() + 9 > MAX_INLINE_ROW 的行必定溢出。
    let overflow_rows = (200_001u64..=(200_000 + deleted))
        .filter(|id| r02_payload(*id).len() + 9 > MAX_INLINE_ROW)
        .count() as i64;
    println!(
        "EVIDENCE R02 accounting: total_pages {} -> {} (growth {growth}), file pages {pages_before} -> \
         {pages_after} (fs growth {fs_growth}), freelist {} -> {} (drained {drained}), \
         vanished-from-chain {vanished}, returned-to-chain {}, allocations {allocations} \
         (>= {overflow_rows} mandatory overflow pages)",
        meta_after.total_pages,
        meta_reuse.total_pages,
        meta_after.freelist_count,
        meta_reuse.freelist_count,
        returned.len()
    );
    // (a) 文件增长必须恰好等于 meta.total_pages 的推进:纯提交阶段既没有截断也没有
    //     “写了页却不记账”的游离页。
    assert_eq!(
        fs_growth, growth,
        "R02: data.gdb grew by {fs_growth} pages but meta.total_pages moved {} -> {} ({growth}); \
         appended pages are not being published to meta",
        meta_after.total_pages,
        meta_reuse.total_pages
    );
    // (b) 插入阶段不归还页:复用后仍挂在链上的页必须都是删除阶段发布过的页。
    assert!(
        returned.is_empty(),
        "R02: the insert-only reinsert phase pushed {} page(s) {returned:?} back onto the meta \
         freelist ({} -> {}); insert must never free pages",
        returned.len(),
        meta_after.freelist_count,
        meta_reuse.freelist_count
    );
    // (c) meta.freelist_count 的下降量必须等于链上真正消失的页数(计数不得凭空漂移)。
    assert_eq!(
        vanished, drained,
        "R02: meta.freelist_count dropped by {drained} pages but {vanished} pages actually left the \
         chain ({} -> {})",
        meta_after.freelist_count,
        meta_reuse.freelist_count
    );
    // (d) 本阶段新追加的页必须立即投用,不得以空闲态躺在 freelist 上。
    assert!(
        freed2.iter().all(|p| i64::from(*p) < meta_after.total_pages as i64),
        "R02: the freelist still lists a page at or beyond the pre-reinsert EOF {} after reuse",
        meta_after.total_pages
    );
    // (e) 核心确定关系:栈空才追加。只要 freelist 还剩空闲页,文件就一个页都不许长;
    //     文件增长了,就说明删除阶段发布的 F1 个空闲页已被全部抽干。
    assert!(
        growth == 0 || drained == meta_after.freelist_count as i64,
        "R02: file grew by {growth} page(s) while {} of {} freed pages were still on the freelist \
         (drained {drained}) — the allocator appended at EOF instead of popping the LIFO stack, so \
         the V1 identity A = growth + drain with drain = min(A, F1) is violated",
        meta_after.freelist_count as i64 - drained,
        meta_after.freelist_count
    );
    // (f) 分配数 A = G + C 必须覆盖必然产生的 overflow 页(每行独占新页,§3.4/§3.5)。
    assert!(
        allocations >= overflow_rows,
        "R02: reinserting {deleted} rows allocated only {allocations} pages \
         (growth {growth} + drained {drained}), but at least {overflow_rows} rows exceed \
         MAX_INLINE_ROW and each needs its own overflow page"
    );

    // --- 6b. 升序插入对照:同构表按主键升序连续装载(规格 required "另做一组升序
    // 插入作为对照"),再删除一个连续主键区间并复用 freed 页。
    let asc_rows: u64 = 10_000;
    must_exec(&mut s, "CREATE TABLE F_BTREE_ASC (id BIGINT PRIMARY KEY, uniq BIGINT UNIQUE, grp BIGINT, payload TEXT)");
    must_exec(&mut s, "CREATE INDEX idx_grp_asc ON F_BTREE_ASC (grp)");
    let t_asc = Instant::now();
    let ascending_ids: Vec<u64> = (1..=asc_rows).collect();
    for chunk in ascending_ids.chunks(250) {
        s.begin().expect("begin ascending insert txn");
        for &id in chunk {
            must_exec(
                &mut s,
                &format!(
                    "INSERT INTO F_BTREE_ASC VALUES ({}, {}, {}, {})",
                    id,
                    id + 2_000_000,
                    id % 50,
                    sql_quote(&r02_payload(id))
                ),
            );
        }
        s.commit().expect("commit ascending insert txn");
    }
    println!("EVIDENCE R02 ascending control: {asc_rows} rows loaded in {:?}", t_asc.elapsed());
    assert_eq!(scalar(&mut s, "SELECT COUNT(*) FROM F_BTREE_ASC"), Value::BigInt(asc_rows as i64));

    db.checkpoint().expect("checkpoint before ascending delete");
    let asc_meta_before = DiskFile::open(&dir.join("data.gdb")).read_meta().expect("meta before ascending delete");
    {
        let mut d = DiskFile::open(&dir.join("data.gdb"));
        let m = d.read_meta().unwrap();
        let tabs = read_catalog(&mut d, m.catalog_root).expect("catalog after ascending load");
        let a = tabs.iter().find(|t| t.name == "f_btree_asc").expect("F_BTREE_ASC def");
        let (arows, aviol) = audit_tree_strict(&mut d, a.row_root, "fresh ascending row tree", true);
        assert!(aviol.is_empty(), "R02: ascending control tree violates the frozen B+Tree contract: {aviol:?}");
        let (aix, aviol2) = audit_tree_strict(
            &mut d,
            a.indexes.iter().find(|(n, _)| n == "idx_grp_asc").unwrap().1,
            "fresh ascending idx_grp_asc",
            true,
        );
        assert!(aviol2.is_empty(), "R02: ascending control index violates the contract: {aviol2:?}");
        assert_eq!(arows.cells as u64, asc_rows, "ascending control row tree must hold every key");
        assert_eq!(aix.cells as u64, asc_rows, "ascending control index must hold every key");
        println!(
            "EVIDENCE R02 ascending tree: leaves={} cells={} height={}; idx leaves={} cells={} height={}",
            arows.leaves.len(), arows.cells, arows.height, aix.leaves.len(), aix.cells, aix.height
        );
    }

    let asc_lo: u64 = 1_500;
    let asc_hi: u64 = 5_499;
    let asc_del_rows = asc_hi - asc_lo + 1;
    // 未提交页不可淘汰,因此按 100 行/事务分批删除(连续区间整体仍覆盖
    // [asc_lo, asc_hi],每笔事务是一次原子提交)。
    let asc_victims: Vec<u64> = (asc_lo..=asc_hi).collect();
    let mut asc_deleted = 0u64;
    for chunk in asc_victims.chunks(100) {
        s.begin().expect("begin ascending delete txn");
        for id in chunk {
            let o = must_exec(&mut s, &format!("DELETE FROM F_BTREE_ASC WHERE id = {id}"));
            assert_eq!(o.affected, 1, "ascending delete of id {id} must affect exactly one row");
            asc_deleted += o.affected;
        }
        s.commit().expect("commit ascending delete txn");
    }
    assert_eq!(asc_deleted, asc_del_rows, "contiguous ascending delete must remove exactly {asc_del_rows} rows");
    db.checkpoint().expect("checkpoint after ascending delete");
    let asc_meta_after = DiskFile::open(&dir.join("data.gdb")).read_meta().expect("meta after ascending delete");
    println!(
        "EVIDENCE R02 contiguous delete [{asc_lo}, {asc_hi}] ({asc_del_rows} rows): freelist_count {} -> {}",
        asc_meta_before.freelist_count, asc_meta_after.freelist_count
    );
    assert!(
        asc_meta_after.freelist_count > asc_meta_before.freelist_count,
        "R02: contiguous deletion must publish freed pages to the freelist ({} -> {})",
        asc_meta_before.freelist_count, asc_meta_after.freelist_count
    );

    let asc_pages_before = fs::metadata(dir.join("data.gdb")).unwrap().len() / PAGE_SIZE as u64;
    let asc_new_ids: Vec<u64> = (120_000u64..(120_000 + asc_del_rows)).collect();
    for chunk in asc_new_ids.chunks(250) {
        s.begin().expect("begin ascending reinsert txn");
        for &id in chunk {
            must_exec(
                &mut s,
                &format!(
                    "INSERT INTO F_BTREE_ASC VALUES ({}, {}, {}, {})",
                    id,
                    id + 2_000_000,
                    id % 50,
                    sql_quote(&r02_payload(id))
                ),
            );
        }
        s.commit().expect("commit ascending reinsert txn");
    }
    let asc_pages_after = fs::metadata(dir.join("data.gdb")).unwrap().len() / PAGE_SIZE as u64;
    db.checkpoint().expect("checkpoint after ascending reinsert");
    let asc_meta_reuse = DiskFile::open(&dir.join("data.gdb")).read_meta().expect("meta after ascending reinsert");
    assert_eq!(scalar(&mut s, "SELECT COUNT(*) FROM F_BTREE_ASC"), Value::BigInt(asc_rows as i64), "ascending table count must be restored after delete + reinsert");
    let asc_consumed = asc_meta_after.freelist_count as i64 - asc_meta_reuse.freelist_count as i64;
    println!(
        "EVIDENCE R02 ascending reuse: file pages {asc_pages_before} -> {asc_pages_after} ({} new), freelist {} -> {} ({} pages consumed)",
        asc_pages_after - asc_pages_before,
        asc_meta_after.freelist_count, asc_meta_reuse.freelist_count, asc_consumed
    );
    assert!(
        asc_consumed > 0,
        "R02: ascending re-insert consumed none of the {} freed pages (freelist {} -> {})",
        asc_meta_after.freelist_count, asc_meta_after.freelist_count, asc_meta_reuse.freelist_count
    );
    assert!(
        asc_pages_after - asc_pages_before < asc_del_rows,
        "R02: re-inserting {asc_del_rows} rows grew the file by {} pages; freed pages are not being reused",
        asc_pages_after - asc_pages_before
    );

    // --- 7. 重启一致性:关闭后重新打开,数据/索引/删除结果全部一致。
    let expected_ids: BTreeSet<u64> = (1..=R02_ROWS).filter(|i| i % 50 != 7).chain(200_001..=(200_000 + deleted)).collect();
    let sample: Vec<u64> = expected_ids.iter().copied().take(400).step_by(2).collect();
    let deleted_sample: Vec<u64> = victims.iter().copied().take(200).step_by(3).collect();
    drop(s);
    drop(db);
    let db2 = Database::open_with_config(&dir, v1_config(8 * 1024 * 1024)).expect("reopen r02 db");
    let mut s2 = db2.session().unwrap();
    assert_eq!(
        scalar(&mut s2, "SELECT COUNT(*) FROM F_BTREE"),
        Value::BigInt(expected_ids.len() as i64),
        "row count after restart"
    );
    for id in &sample {
        let (r, _) = must_select(&mut s2, &format!("SELECT payload FROM F_BTREE WHERE id = {id}"));
        assert_eq!(r.len(), 1, "id {id} missing after restart");
        let p = match &r[0][0] {
            Value::Text(t) => t.clone(),
            other => panic!("payload type {other:?} for id {id}"),
        };
        assert_eq!(p, r02_payload(*id), "payload differs after restart for id {id}");
    }
    for id in &deleted_sample {
        let (r, _) = must_select(&mut s2, &format!("SELECT id FROM F_BTREE WHERE id = {id}"));
        assert!(r.is_empty(), "deleted id {id} reappeared after restart");
    }
    let (g2, _) = must_select(&mut s2, "SELECT id FROM F_BTREE WHERE grp = 7");
    assert_eq!(g2.len(), want_grp7, "secondary index after restart must match the live rows");
    let (uniq2, _) = must_select(&mut s2, "SELECT id FROM F_BTREE WHERE uniq = 1000042");
    assert_eq!(uniq2.len(), 1, "unique index lookup after restart");
    assert_eq!(
        must_select(&mut s2, "SELECT COUNT(*) FROM F_BTREE").0[0][0],
        Value::BigInt(expected_ids.len() as i64),
        "count via full scan after restart"
    );
    assert_eq!(
        must_select(&mut s2, "SELECT COUNT(*) FROM F_BTREE_ASC").0[0][0],
        Value::BigInt(asc_rows as i64),
        "ascending control table must survive restart"
    );
    let (asc_gone, _) = must_select(&mut s2, &format!("SELECT id FROM F_BTREE_ASC WHERE id >= {asc_lo} AND id <= {asc_hi}"));
    assert!(asc_gone.is_empty(), "contiguous deleted range must stay gone after restart");
    let (asc_new, _) = must_select(&mut s2, "SELECT id FROM F_BTREE_ASC WHERE id >= 120000");
    assert_eq!(asc_new.len() as u64, asc_del_rows, "ascending reinserted rows must survive restart");

    // --- 8. 全库结构审计(独立解析 data.gdb)。
    let mut disk = DiskFile::open(&dir.join("data.gdb"));
    let meta = disk.read_meta().expect("meta");
    let (cat, cat_viol) = audit_tree(&mut disk, meta.catalog_root, "catalog");
    assert!(cat_viol.is_empty(), "R02: catalog tree structure violations: {cat_viol:?}");
    let tables = read_catalog(&mut disk, meta.catalog_root).expect("catalog table defs");
    let f = tables.iter().find(|t| t.name == "f_btree").expect("F_BTREE in catalog");
    let (row_tree, row_viol) = audit_tree(&mut disk, f.row_root, "F_BTREE row tree");
    assert!(row_viol.is_empty(), "R02: row tree violations: {row_viol:?}");
    let idx_root = f.indexes.iter().find(|(n, _)| n == "idx_grp").map(|(_, r)| *r).expect("idx_grp root");
    let (idx_tree, idx_viol) = audit_tree(&mut disk, idx_root, "idx_grp");
    assert!(idx_viol.is_empty(), "R02: idx_grp tree violations: {idx_viol:?}");
    let uniq_root = f.indexes.iter().find(|(n, _)| n.contains("uniq")).map(|(_, r)| *r).expect("unique index root");
    let (_, uniq_viol) = audit_tree(&mut disk, uniq_root, "uniq index");
    assert!(uniq_viol.is_empty(), "R02: unique index tree violations: {uniq_viol:?}");

    let total_pages = disk.page_count() as u32;
    let mut used_by_trees: BTreeSet<u32> = BTreeSet::new();
    used_by_trees.extend(cat.pages.iter());
    used_by_trees.extend(row_tree.pages.iter());
    used_by_trees.extend(idx_tree.pages.iter());
    for t in &tables {
        used_by_trees.insert(t.row_root);
        for (_, r) in &t.indexes {
            used_by_trees.insert(*r);
        }
    }
    let mut free_type_pages = 0u64;
    let mut bad_type_pages = 0u64;
    for p in 0..total_pages {
        let page = disk.read_page(p).expect("every page must be readable");
        match page[0] {
            PAGE_FREE => free_type_pages += 1,
            PAGE_META | PAGE_INTERNAL | PAGE_LEAF | PAGE_OVERFLOW => {}
            _ => bad_type_pages += 1,
        }
    }
    println!(
        "EVIDENCE R02 disk: pages={total_pages} meta.total_pages={} row_tree leaves={} cells={} height={} | idx_grp leaves={} cells={} height={} | catalog pages={} height={} | freelist meta={} on-disk={}",
        meta.total_pages,
        row_tree.leaves.len(),
        row_tree.cells,
        row_tree.height,
        idx_tree.leaves.len(),
        idx_tree.cells,
        idx_tree.height,
        cat.pages.len(),
        cat.height,
        meta.freelist_count,
        free_type_pages
    );
    assert_eq!(meta.total_pages, total_pages as u64, "meta.total_pages must match the file length");
    assert_eq!(bad_type_pages, 0, "pages with an unknown page type");
    assert_eq!(free_type_pages, meta.freelist_count as u64, "on-disk free pages vs meta.freelist_count");
    // 当前 freelist 上的页不得同时被任何活树引用(重用后的页已从 freelist 摘除)。
    for p in freed2.iter() {
        assert!(
            !row_tree.pages.contains(p) && !idx_tree.pages.contains(p) && !cat.pages.contains(p),
            "R02: page {p} is on the meta freelist and still referenced by a live tree"
        );
    }
    assert_eq!(
        freed2.len(),
        meta.freelist_count as usize,
        "R02: freelist chain length must match meta after reuse"
    );
    assert_eq!(row_tree.cells as u64, expected_ids.len() as u64, "row tree cell count must equal visible rows");
    assert_eq!(idx_tree.cells as u64, expected_ids.len() as u64, "secondary index entries must equal visible rows");
    assert!(row_tree.height >= 3, "100k rows must produce a deep tree, got height {}", row_tree.height);

    // 溢出链:每个溢出描述符必须能拼回声明长度(storage-format.md §3.5)。
    let mut overflow_chains = 0usize;
    for p in row_tree.leaves.iter().take(2000) {
        let cs = disk.leaf_cells(*p).expect("leaf cells");
        for c in &cs {
            if c.value_kind == 1 {
                let v = disk.cell_value(c).expect("overflow chain must reassemble to the declared length");
                assert_eq!(v.len() as u32, c.overflow_total, "overflow chain length");
                let blob = decode_row_blob(&v).expect("overflow row blob must be a JSON row array");
                assert_eq!(blob.len(), 4, "overflowed row must still have 4 columns, got {blob:?}");
                overflow_chains += 1;
            }
        }
    }
    println!("EVIDENCE R02 overflow chains verified={overflow_chains} (rows > MAX_INLINE_ROW=2048)");
    assert!(overflow_chains > 0, "R02: expected some overflow rows for payloads up to 2240 bytes");

    // 内联行 blob 必须与 SQL 返回值一致(抽查)。
    let mut checked_inline = 0usize;
    for p in row_tree.leaves.iter().take(300) {
        let cs = disk.leaf_cells(*p).expect("leaf cells");
        for c in &cs {
            if c.value_kind != 0 {
                continue;
            }
            let blob = decode_row_blob(&c.inline).expect("inline row blob");
            let id = match blob[0] {
                Value::BigInt(v) => v as u64,
                ref o => panic!("unexpected pk {o:?}"),
            };
            assert_eq!(blob[1], Value::BigInt((id + 1_000_000) as i64), "disk uniq column mismatch for {id}");
            assert_eq!(blob[2], Value::BigInt((id % 50) as i64), "disk grp column mismatch for {id}");
            let p_text = match &blob[3] {
                Value::Text(t) => t.clone(),
                o => panic!("payload type {o:?}"),
            };
            assert_eq!(p_text, r02_payload(id), "disk payload mismatch for {id}");
            checked_inline += 1;
        }
    }
    println!("EVIDENCE R02 inline row blobs verified from disk: {checked_inline}");

    drop(s2);
    drop(db2);
    let _ = fs::remove_dir_all(&dir);
}




// ===========================================================================
// R02 回归 —— 含单引号的 TEXT 载荷:转义语义 + 原样持久化/回读
// ===========================================================================
//
// 规格依据:spec/v1/sql.md §1(`''` 转义)、PRODUCT_REQUIREMENTS_V1 §R02
// (TEXT 载荷必须逐字节持久化并原样回读)。历史缺陷:本文件的 `sql_quote`
// 曾被写成 `s.replace("''", "''")` —— 把原文替换成原文,是空操作,任何含
// 单引号的载荷都会退化成未闭合/被截断的字面量。下面的夹具只用公开 API
// (Session::execute / query / checkpoint / 重启重开),不触碰任何冻结种子、
// 行数或阈值;在未修复的实现上,第 0 步的金标准断言与第 1 步的 INSERT 都会失败。

/// 含单引号的确定性 TEXT 载荷:覆盖空串、单个/连续/首尾引号、注入样式串,
/// 以及超过 `MAX_INLINE_ROW = 2048` 的长载荷(引号必须走溢出链也能原样回读)。
fn quoted_payloads() -> Vec<String> {
    let mut v: Vec<String> = vec![
        "O'Brien".into(),
        "".into(),
        "'".into(),
        "''".into(),
        "'''".into(),
        "'leading and trailing '".into(),
        "it's a 'test' of '' doubling".into(),
        "'); DROP TABLE Q_TEXT; --".into(),
        "back\\slash 'and' quote".into(),
        "'".repeat(9).into(),
    ];
    // 两条 >2048B 的载荷:每 100 字符插一个单引号,末尾也以引号结束。
    for (base, len) in [('a', 3000usize), ('Z', 2101usize)] {
        let mut s = String::with_capacity(len + 1);
        for i in 0..len {
            if i % 100 == 37 {
                s.push('\'');
            } else {
                s.push(char::from(base as u8 - (i % 7) as u8));
            }
        }
        s.push('\'');
        v.push(s);
    }
    v
}

#[test]
fn r02_sql_quote_single_quotes_roundtrip_and_restart() {
    let payloads = quoted_payloads();
    let quoted: Vec<&String> = payloads.iter().filter(|p| p.contains('\'')).collect();
    assert!(
        quoted.len() >= payloads.len() - 1,
        "fixture must be about single quotes (only {} of {} payloads contain one)",
        quoted.len(),
        payloads.len()
    );

    // --- 0. 转义语义金标准(空转义实现必在此失败)。
    assert_eq!(sql_quote("O'Brien"), "'O''Brien'", "sql_quote must double every single quote");
    assert_eq!(sql_quote("'"), "''''");
    assert_eq!(sql_quote("a''b"), "'a''''b'");
    assert_eq!(sql_quote("plain"), "'plain'", "quote-free text must stay untouched");
    for p in &payloads {
        let q = sql_quote(p);
        let n = p.chars().filter(|c| *c == '\'').count();
        assert_eq!(
            q.chars().count(),
            p.chars().count() + 2 + n,
            "R02/quote: escaping payload {p:?} must add exactly one quote per quote (got {q})"
        );
        assert!(q.starts_with('\'') && q.ends_with('\''), "R02/quote: literal must be quoted: {q}");
        assert!(
            !q[1..q.len() - 1].replace("''", "").contains('\''),
            "R02/quote: payload {p:?} escaped to {q} still has a bare quote — the literal would close early"
        );
    }

    // --- 1. 经公开 API 插入(显式事务)。
    let dir = temp_dir("qtext");
    let db = Database::open_with_config(&dir, v1_config(8 * 1024 * 1024)).expect("open qtext db");
    let mut s = db.session().unwrap();
    must_exec(&mut s, "CREATE TABLE Q_TEXT (id BIGINT PRIMARY KEY, payload TEXT)");
    s.begin().expect("begin quoted txn");
    for (i, p) in payloads.iter().enumerate() {
        let id = (i + 1) as i64;
        must_exec(&mut s, &format!("INSERT INTO Q_TEXT VALUES ({id}, {})", sql_quote(p)));
    }
    s.commit().expect("commit quoted txn");

    // 注入样式串必须只是数据:表与行数都不能被改写。
    assert_eq!(
        scalar(&mut s, "SELECT COUNT(*) FROM Q_TEXT"),
        Value::BigInt(payloads.len() as i64),
        "R02/quote: escaped payloads must be data, not syntax (row count changed)"
    );

    // --- 2. 逐行字节级回读。
    let (rows, _) = must_select(&mut s, "SELECT id, payload FROM Q_TEXT ORDER BY id");
    assert_eq!(rows.len(), payloads.len(), "R02/quote: all rows must be readable");
    let mut mismatch = 0usize;
    for (i, p) in payloads.iter().enumerate() {
        let id = match &rows[i][0] {
            Value::BigInt(v) => *v,
            other => panic!("unexpected pk {other:?}"),
        };
        assert_eq!(id, (i + 1) as i64, "R02/quote: pk must match the fixture order");
        if rows[i][1] != Value::Text(p.clone()) {
            mismatch += 1;
            println!("EVIDENCE R02 quote id={id} want={p:?} got={:?}", rows[i][1]);
        }
    }
    assert_eq!(
        mismatch, 0,
        "R02: {mismatch} of {} single-quote TEXT payloads did not round-trip byte-for-byte",
        payloads.len()
    );

    // --- 3. 同样的字面量出现在 WHERE 谓词里也必须命中同一行。
    for (i, p) in payloads.iter().enumerate() {
        let (hit, _) = must_select(
            &mut s,
            &format!("SELECT id FROM Q_TEXT WHERE payload = {}", sql_quote(p)),
        );
        assert_eq!(
            hit.len(),
            1,
            "R02/quote: equality probe on escaped payload {p:?} must hit exactly one row, got {}",
            hit.len()
        );
        assert_eq!(hit[0][0], Value::BigInt((i + 1) as i64), "R02/quote: payload {p:?} matched the wrong row");
    }

    // --- 4. 检查点 + 关闭重开:引号数据必须留在磁盘上。
    db.checkpoint().expect("checkpoint quoted rows");
    drop(s);
    drop(db);
    let db2 = Database::open(&dir).expect("reopen qtext db");
    let mut s2 = db2.session().unwrap();
    let (rows2, _) = must_select(&mut s2, "SELECT id, payload FROM Q_TEXT ORDER BY id");
    assert_eq!(rows2.len(), payloads.len(), "R02/quote: quoted rows must survive restart");
    let mut lost = 0usize;
    for (i, p) in payloads.iter().enumerate() {
        if rows2[i][1] != Value::Text(p.clone()) {
            lost += 1;
            println!("EVIDENCE R02 quote restart id={} want={p:?} got={:?}", i + 1, rows2[i][1]);
        }
    }
    assert_eq!(
        lost, 0,
        "R02: {lost} single-quote TEXT payloads changed on disk after checkpoint + restart"
    );
    println!(
        "EVIDENCE R02 quote-escape fixture: {} payloads (longest {} bytes, {} containing quotes) \
         round-tripped via INSERT/SELECT/WHERE/checkpoint/reopen",
        payloads.len(),
        payloads.iter().map(|p| p.len()).max().unwrap_or(0),
        quoted.len()
    );

    drop(s2);
    drop(db2);
    let _ = fs::remove_dir_all(&dir);
}

// ===========================================================================
// R03 — 增量 WAL、检查点、段安全回收(不做全量 catalog 序列化)
// ===========================================================================
//
// 规格依据:PRODUCT_REQUIREMENTS_V1 §R03、spec/v1/wal-checkpoint.md §2/§3/§4。
// 冻结口径:
//   * 提交记录 = 本事务全部脏页后像(page_count + page_id + 4096B),提交不序列化
//     Catalog;
//   * 100 MiB 基线更新一行 → 新写 WAL 必须 < 1 MiB;
//   * 检查点四阶段 A 刷脏 / B 发布 Checkpoint 记录 / C 落 meta / D 回收旧段;
//   * 回收只删除“全部记录 lsn <= checkpoint_lsn 且非当前段”的段,含 Checkpoint
//     记录的段必须保留。

#[allow(dead_code)]
fn r03_config(pool: usize, segment: u64, threshold: u64) -> Config {
    Config {
        buffer_pool_bytes: pool,
        lock_timeout: std::time::Duration::from_millis(5000),
        wal_segment_bytes: segment,
        wal_checkpoint_threshold_bytes: threshold,
    }
}

#[allow(dead_code)]
fn r03_payload(seed: u64, id: u64) -> String {
    row_payload(seed, id, R03_PAYLOAD_LEN)
}

#[test]
fn r03_incremental_wal_checkpoint_and_reclaim() {
    let dir = temp_dir("r03");
    // 阈值 0 = 关闭自动检查点,以便逐字节观察 WAL 增长与手动检查点行为。
    let db = Database::open_with_config(&dir, r03_config(8 * 1024 * 1024, 4 * 1024 * 1024, 0)).expect("open r03");
    let mut s = db.session().unwrap();

    // --- 1. 建 65 张表(T_MAIN + 64 个小表)、装载 >=100 MiB 用户数据(强制 catalog 有体量)。
    let t0 = Instant::now();
    must_exec(&mut s, "CREATE TABLE T_MAIN (id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)");
    let mut user_payload = 0u64;
    let all_ids: Vec<u64> = (1..=R03_ROWS).collect();
    for chunk in all_ids.chunks(250) {
        s.begin().expect("begin r03 load txn");
        for &id in chunk {
            let p = r03_payload(R03_SEED, id);
            user_payload += p.len() as u64;
            must_exec(&mut s, &format!("INSERT INTO T_MAIN VALUES ({id}, {}, {})", id % 100, sql_quote(&p)));
        }
        s.commit().expect("commit r03 load txn");
    }
    for t in 0..R03_EXTRA_TABLES {
        must_exec(&mut s, &format!("CREATE TABLE T_X{t} (id BIGINT PRIMARY KEY, v BIGINT, note TEXT)"));
        s.begin().expect("begin x txn");
        for id in 1..=20u64 {
            must_exec(&mut s, &format!("INSERT INTO T_X{t} VALUES ({id}, {}, {})", id * 7, sql_quote(&format!("row-{t}-{id}"))));
        }
        s.commit().expect("commit x txn");
    }
    println!(
        "EVIDENCE R03 baseline: {} rows + {} extra tables ({} total) in {:?}, user payload = {} bytes (min {R03_MIN_USER_PAYLOAD_BYTES})",
        R03_ROWS,
        R03_EXTRA_TABLES,
        R03_EXTRA_TABLES + 1,
        t0.elapsed(),
        user_payload
    );
    assert!(
        user_payload >= R03_MIN_USER_PAYLOAD_BYTES,
        "R03: baseline user payload is {user_payload} bytes, must be >= {R03_MIN_USER_PAYLOAD_BYTES}"
    );
    assert_eq!(
        scalar(&mut s, "SELECT COUNT(*) FROM T_MAIN"),
        Value::BigInt(R03_ROWS as i64),
        "baseline row count"
    );
    for t in [0u64, 17, R03_EXTRA_TABLES - 1] {
        assert_eq!(
            scalar(&mut s, &format!("SELECT COUNT(*) FROM T_X{t}")),
            Value::BigInt(20),
            "extra table T_X{t} row count"
        );
    }

    // --- 2. WAL 字节级校验:每条记录 CRC/结构合法,lsn 从 1 严格递增,类型闭合。
    let wal = WalView::load(&dir);
    let segments = wal.segment_ids();
    println!(
        "EVIDENCE R03 wal after load: segments={:?} records={} total_bytes={} torn={:?}",
        segments,
        wal.records.len(),
        wal.total_bytes(),
        wal.tail_torn
    );
    assert!(wal.tail_torn.is_none(), "R03: WAL tail is torn although no crash happened: {:?}", wal.tail_torn);
    assert!(wal.records.len() >= R03_ROWS as usize / 250, "expected one commit record per load txn, got {}", wal.records.len());
    assert_eq!(wal.records.first().map(|r| r.lsn), Some(1), "lsn must start at 1");
    for w in wal.records.windows(2) {
        assert!(w[1].lsn > w[0].lsn, "lsn must strictly increase: {} then {}", w[0].lsn, w[1].lsn);
    }
    assert!(wal.records.iter().all(|r| r.intact), "every WAL record must be CRC-intact");
    let commit_count = wal.records.iter().filter(|r| r.kind == RECORD_COMMIT).count();
    assert_eq!(commit_count, wal.records.len(), "no checkpoint was requested yet, so no checkpoint records may exist");
    let data_bytes: u64 = fs::read_dir(&dir).unwrap().filter_map(|e| fs::metadata(e.unwrap().path()).ok()).map(|m| m.len()).sum();
    println!("EVIDENCE R03 dir bytes (data+wal) = {data_bytes}, wal share = {:.1}%", wal.total_bytes() as f64 / data_bytes as f64 * 100.0);

    // 每个 commit payload 必须正好是 page_count × (4 + 4096) 字节(WAL §1)。
    let max_pages = wal.records.iter().map(|r| r.pages.len()).max().unwrap_or(0);
    let meta_carrying = wal.records.iter().filter(|r| r.pages.contains(&0)).count();
    println!(
        "EVIDENCE R03 commit records: max pages/record={max_pages} ({} KiB), records carrying a meta (page 0) image = {meta_carrying}/{}",
        max_pages * PAGE_SIZE / 1024,
        wal.records.len()
    );
    // wal-checkpoint.md §3e 明确允许提交记录携带 meta 后像(推进 total_pages/freelist),
    // 因此这里不断言「绝不写 meta」,而是断言冻结口径本身:提交量必须是事务工作集的
    // 函数,而不是数据库体量(250 行 × 1500B 的插入 ≈ 0.37 MiB 用户数据)。
    assert!(
        max_pages * PAGE_SIZE <= 2 * R03_MAX_WAL_PER_COMMIT as usize,
        "R03: a 250-row commit carried {max_pages} pages = {} KiB; commits must stay proportional to the transaction, not the {} MiB database",
        max_pages * PAGE_SIZE / 1024,
        user_payload / MiB
    );
    let per_txn_user_bytes = 250 * R03_PAYLOAD_LEN as u64;
    println!(
        "EVIDENCE R03 amplification: max commit = {} KiB for {} KiB of user rows in that transaction ({:.2}x, db = {} MiB)",
        max_pages * PAGE_SIZE / 1024,
        per_txn_user_bytes / 1024,
        (max_pages * PAGE_SIZE) as f64 / per_txn_user_bytes as f64,
        user_payload / MiB
    );

    // --- 3. 检查点:发布 Checkpoint 记录 + meta 后像,并回收旧段。
    let wal_before = WalView::load(&dir);
    let bytes_before = wal_before.total_bytes();
    let segments_before = wal_before.segment_ids();
    let last_lsn = wal_before.records.last().map(|r| r.lsn).unwrap_or(0);
    db.checkpoint().expect("manual checkpoint");
    let wal_cp = WalView::load(&dir);
    let cp_records: Vec<&WalRecord> = wal_cp.records.iter().filter(|r| r.kind == RECORD_CHECKPOINT).collect();
    println!(
        "EVIDENCE R03 checkpoint: wal bytes {bytes_before} -> {}, segments {:?} -> {:?}, checkpoint records={}, checkpoint_lsn={:?}, last commit lsn={last_lsn}",
        wal_cp.total_bytes(),
        segments_before,
        wal_cp.segment_ids(),
        cp_records.len(),
        cp_records.first().and_then(|r| r.checkpoint_lsn),
    );
    assert_eq!(cp_records.len(), 1, "one manual checkpoint must publish exactly one checkpoint record");
    let cp = cp_records[0];
    assert_eq!(
        cp.checkpoint_lsn, Some(last_lsn),
        "R03: checkpoint_lsn must be the last committed lsn ({last_lsn}), got {:?}",
        cp.checkpoint_lsn
    );
    // 冻结格式:checkpoint payload = checkpoint_lsn u64 + meta 整页后像(4096B),
    // 记录总长 = 32 + 8 + 4096 + 4。任何把整库/整 catalog 塞进检查点记录的做法都会
    // 让长度超过这个定值。
    assert_eq!(
        cp.length,
        WAL_HEADER_LEN + 8 + PAGE_SIZE + 4,
        "R03: checkpoint record must be exactly checkpoint_lsn + one meta page image"
    );
    let cmeta = cp.checkpoint_meta.clone().expect("checkpoint record carries a meta image");
    {
        let mut d2 = DiskFile::open(&dir.join("data.gdb"));
        let page0 = d2.read_page(0).expect("page 0").to_vec();
        let live = d2.read_meta().expect("live meta");
        println!(
            "EVIDENCE R03 checkpoint meta image: type={} magic_ok={} equals_page0={} lsn_in_image={}",
            cmeta[0],
            u32_at(&cmeta, 16) == META_MAGIC,
            cmeta == page0,
            u64_at(&cmeta, 48)
        );
        assert_eq!(cmeta[0], PAGE_META, "the checkpoint payload must be a meta page image (page_type @0)");
        assert_eq!(u64_at(&cmeta, 4), cp.lsn, "R03: published meta page_lsn must be the checkpoint record lsn");
        assert_eq!(u32_at(&cmeta, 16), META_MAGIC, "checkpoint meta image must hold the meta magic");
        assert_eq!(u64_at(&cmeta, 48), live.last_checkpoint_lsn, "R03: published meta image must agree with on-disk meta.last_checkpoint_lsn");
        assert_eq!(u64_at(&cmeta, 56), live.total_pages, "published meta image must agree with on-disk total_pages");
    }
    // Checkpoint 记录里的 meta 页必须与磁盘 page 0 一致(冻结阶段 C)。
    {
        let mut disk = DiskFile::open(&dir.join("data.gdb"));
        let m = disk.read_meta().expect("meta after checkpoint");
        println!("EVIDENCE R03 meta.last_checkpoint_lsn = {}", m.last_checkpoint_lsn);
        assert_eq!(m.last_checkpoint_lsn, last_lsn, "R03: meta.last_checkpoint_lsn must equal the published checkpoint lsn");
    }
    let segs_after = wal_cp.segment_ids();
    assert!(segs_after.last().unwrap() >= segs_after.first().unwrap(), "segment ids must be ordered");
    for w in segs_after.windows(2) {
        assert_eq!(w[1], w[0] + 1, "R03: retained WAL segments must be contiguous, got {segs_after:?} (reclamation may only drop a prefix)");
    }
    assert!(segs_after.len() < segments_before.len(), "R03: checkpoint must reclaim the WAL segments covered by checkpoint_lsn ({} -> {})", segments_before.len(), segs_after.len());
    assert!(wal_cp.total_bytes() < bytes_before, "R03: WAL bytes must shrink after reclamation ({bytes_before} -> {})", wal_cp.total_bytes());
    // 含 checkpoint 记录的段必须保留(WAL §3)。
    assert!(wal_cp.records.iter().any(|r| r.kind == RECORD_CHECKPOINT), "the segment holding the checkpoint record must survive reclamation");

    // --- 4. 100 MiB 基线上的单行更新:WAL 增量必须 < 1 MiB(R03 冻结口径)。
    let base = WalView::load(&dir);
    let base_bytes = base.total_bytes();
    let target = 42_424u64;
    let t1 = Instant::now();
    must_exec(&mut s, &format!("UPDATE T_MAIN SET payload = {} WHERE id = {target}", sql_quote(&r03_payload(R03_SEED ^ 0x99, target))));
    let delta = WalView::load(&dir).total_bytes() - base_bytes;
    let one = WalView::load(&dir);
    let rec = one.records.last().expect("commit record for the update");
    println!(
        "EVIDENCE R03 single-row update on {} MiB baseline: wal delta = {} bytes ({} pages) in {:?}, limit {R03_MAX_WAL_PER_COMMIT}",
        user_payload / MiB,
        delta,
        rec.pages.len(),
        t1.elapsed()
    );
    assert!(
        delta < R03_MAX_WAL_PER_COMMIT,
        "R03: a one-row update appended {delta} WAL bytes on a {} MiB database, limit {R03_MAX_WAL_PER_COMMIT}",
        user_payload / MiB
    );
    assert!(
        rec.pages.len() * PAGE_SIZE <= R03_MAX_WAL_PER_COMMIT as usize,
        "R03: the single-row update commit carries {} pages = {} KiB, limit {} KiB",
        rec.pages.len(),
        rec.pages.len() * PAGE_SIZE / 1024,
        R03_MAX_WAL_PER_COMMIT as usize / 1024
    );
    // independent-acceptance.md §R03 场景 2:遍历 catalog BTree 收集 catalog 页
    // 集合,断言单行更新的 Commit 记录不含 catalog 页(证明提交没有序列化整个 Catalog)。
    {
        let mut disk = DiskFile::open(&dir.join("data.gdb"));
        let m = disk.read_meta().expect("R03: meta for catalog page set");
        let (catalog, _) = audit_tree(&mut disk, m.catalog_root, "catalog for update");
        let catalog_overlap: Vec<u32> = rec.pages.iter().copied().filter(|p| catalog.pages.contains(p)).collect();
        println!(
            "EVIDENCE R03 single-row update commit pages: {:?}; catalog tree pages = {}; overlap = {:?}",
            rec.pages,
            catalog.pages.len(),
            catalog_overlap
        );
        assert!(
            catalog.pages.len() >= 2,
            "R03: the catalog tree must span multiple pages with {} tables, got {} pages; a single-page catalog cannot prove incremental commits",
            R03_EXTRA_TABLES + 1,
            catalog.pages.len()
        );
        assert!(
            catalog_overlap.is_empty(),
            "R03: the single-row update commit must not carry catalog pages, carried {catalog_overlap:?}"
        );
    }

    let (rows, _) = must_select(&mut s, &format!("SELECT payload FROM T_MAIN WHERE id = {target}"));
    assert_eq!(
        rows[0][0],
        Value::Text(r03_payload(R03_SEED ^ 0x99, target)),
        "updated payload must be readable"
    );

    // --- 5. 提交不做全量 catalog 序列化:在第 65 张表之后再建两张表,
    //        DDL 提交增量必须远小于 catalog 体量,且不随表数量线性膨胀。
    let cat_pages: usize = {
        let mut d = DiskFile::open(&dir.join("data.gdb"));
        let m = d.read_meta().unwrap();
        audit_tree(&mut d, m.catalog_root, "catalog").0.pages.len()
    };
    let b0 = WalView::load(&dir).total_bytes();
    must_exec(&mut s, "CREATE TABLE T_DDL_A (id BIGINT PRIMARY KEY, v BIGINT)");
    let ddl_delta_a = WalView::load(&dir).total_bytes() - b0;
    let b1 = WalView::load(&dir).total_bytes();
    must_exec(&mut s, "CREATE TABLE T_DDL_B (id BIGINT PRIMARY KEY, v BIGINT)");
    let ddl_delta_b = WalView::load(&dir).total_bytes() - b1;
    println!(
        "EVIDENCE R03 DDL commit increments: {ddl_delta_a} / {ddl_delta_b} bytes with {} tables (catalog pages={cat_pages})",
        R03_EXTRA_TABLES + 3
    );
    assert!(ddl_delta_a < R03_MAX_WAL_PER_COMMIT && ddl_delta_b < R03_MAX_WAL_PER_COMMIT, "R03: DDL commits must stay incremental: {ddl_delta_a}/{ddl_delta_b}");
    assert_eq!(ddl_delta_a, ddl_delta_b, "R03: identical DDL commits must write the same WAL delta; differing sizes indicate whole-catalog re-serialization");

    // --- 6. 反复检查点:段必须被回收,WAL 不得无界增长。
    let mut cycle_bytes = Vec::new();
    let mut cycle_segments = Vec::new();
    let mut prev_cp_lsn = WalView::load(&dir)
        .records
        .iter()
        .rev()
        .find(|r| r.kind == RECORD_CHECKPOINT)
        .and_then(|r| r.checkpoint_lsn)
        .unwrap_or(0);
    for k in 0..5u64 {
        s.begin().expect("begin cycle txn");
        for i in 1..=200u64 {
            let id = (k + 1) * 100_000 + i;
            must_exec(&mut s, &format!("INSERT INTO T_MAIN VALUES ({id}, {}, {})", id % 100, sql_quote(&r03_payload(R03_SEED, id))));
        }
        s.commit().expect("commit cycle txn");
        db.checkpoint().expect("cycle checkpoint");
        let w = WalView::load(&dir);
        cycle_bytes.push(w.total_bytes());
        cycle_segments.push(w.segment_ids().len());
        let cps = w.records.iter().filter(|r| r.kind == RECORD_CHECKPOINT).count();
        let last_cp_lsn = w
            .records
            .iter()
            .rev()
            .find(|r| r.kind == RECORD_CHECKPOINT)
            .and_then(|r| r.checkpoint_lsn)
            .unwrap_or(0);
        println!(
            "EVIDENCE R03 cycle {k}: wal bytes {} segments {:?}, {cps} checkpoint records (latest checkpoint_lsn {last_cp_lsn})",
            w.total_bytes(),
            w.segment_ids()
        );
        // WAL §3 只回收「全部记录 lsn <= checkpoint_lsn 且非当前段」的段,含 checkpoint
        // 记录的当前段必须保留 → checkpoint 记录会在当前段内累积,直到该段写满轮转。
        // 冻结口径是 WAL 有界 + 段连续,因此这里断言体量而不是记录条数。
        assert!(
            w.total_bytes() < 4 * 1024 * 1024 + R03_MAX_WAL_PER_COMMIT as u64,
            "R03: WAL exceeded the 4 MiB segment size after repeated checkpoints: {} bytes",
            w.total_bytes()
        );
        assert!(last_cp_lsn > prev_cp_lsn, "R03: every checkpoint must publish a strictly newer checkpoint_lsn ({prev_cp_lsn} -> {last_cp_lsn})");
        prev_cp_lsn = last_cp_lsn;
        let ids = w.segment_ids();
        assert!(!ids.is_empty(), "R03: the WAL directory must always keep the active segment");
        for pair in ids.windows(2) {
            assert_eq!(pair[1], pair[0] + 1, "R03: retained segments must stay contiguous, got {ids:?}");
        }
    }
    let max_cycle = *cycle_bytes.iter().max().unwrap();
    println!("EVIDENCE R03 cycle wal sizes {:?}, segments {:?}", cycle_bytes, cycle_segments);
    assert!(max_cycle < 4 * 1024 * 1024 + R03_MAX_WAL_PER_COMMIT as u64, "R03: WAL grows unbounded across checkpoint cycles (max {max_cycle} bytes with a 4 MiB segment size)");
    assert_eq!(
        scalar(&mut s, "SELECT COUNT(*) FROM T_MAIN"),
        Value::BigInt((R03_ROWS + 1000) as i64),
        "row count after insert/checkpoint cycles"
    );

    // --- 7. 幂等:没有新脏页时再次检查点不得追加记录。
    let before_idempotent = WalView::load(&dir);
    db.checkpoint().expect("second checkpoint (no dirty pages)");
    let after_idempotent = WalView::load(&dir);
    println!(
        "EVIDENCE R03 idempotent checkpoint: records {} -> {}, bytes {} -> {}",
        before_idempotent.records.len(),
        after_idempotent.records.len(),
        before_idempotent.total_bytes(),
        after_idempotent.total_bytes()
    );
    let new_records = after_idempotent.records.len() - before_idempotent.records.len();
    let new_bytes = after_idempotent.total_bytes() - before_idempotent.total_bytes();
    // 空脏页集合上再次检查点:允许发布一条 Checkpoint 记录(32 + 8 + 4096 + 4),
    // 但不得重写任何数据/catalog 页,也不得产生 commit 记录。
    assert_eq!(new_records, 1, "R03: a checkpoint on a clean database may only publish its own record");
    let only = after_idempotent.records.last().unwrap();
    assert_eq!(only.kind, RECORD_CHECKPOINT, "R03: only a checkpoint record may be appended");
    assert_eq!(
        new_bytes,
        (WAL_HEADER_LEN + 8 + PAGE_SIZE + 4) as u64,
        "R03: the extra WAL bytes must be exactly one meta-image checkpoint record ({new_bytes} written)"
    );
    assert_eq!(
        after_idempotent.records.iter().filter(|r| r.kind == RECORD_COMMIT).count(),
        before_idempotent.records.iter().filter(|r| r.kind == RECORD_COMMIT).count(),
        "R03: no commit records may appear without a transaction"
    );

    // --- 8. 重启:检查点后的库必须能从 (data.gdb + 残留 WAL) 完整恢复。
    let expected: u64 = R03_ROWS + 1000;
    drop(s);
    drop(db);
    let db2 = Database::open_with_config(&dir, r03_config(8 * 1024 * 1024, 4 * 1024 * 1024, 0)).expect("reopen r03");
    let mut s2 = db2.session().unwrap();
    assert_eq!(scalar(&mut s2, "SELECT COUNT(*) FROM T_MAIN"), Value::BigInt(expected as i64), "count after restart");
    // 循环批次写入的 id 为 (k+1)*100_000 + i,抽样必须落在真实存在的键上。
    for id in [1u64, 33_333, 42_424, R03_ROWS - 1, 100_200, 300_050, 500_200] {
        let (r, _) = must_select(&mut s2, &format!("SELECT payload FROM T_MAIN WHERE id = {id}"));
        assert_eq!(r.len(), 1, "row {id} must survive restart");
        let want = if id == 42_424 {
            r03_payload(R03_SEED ^ 0x99, id)
        } else {
            r03_payload(R03_SEED, id)
        };
        assert_eq!(r[0][0], Value::Text(want), "payload of row {id} must be byte-identical after restart");
    }
    let (agg, _) = must_select(&mut s2, "SELECT COUNT(*) FROM T_MAIN WHERE grp < 100");
    assert_eq!(agg[0][0], Value::BigInt(expected as i64), "index-independent aggregate after restart");
    let (sum_rows, _) = must_select(&mut s2, "SELECT SUM(id) FROM T_MAIN");
    let want_sum: i64 = (1..=R03_ROWS)
        .chain(100_001..=100_200)
        .chain(200_001..=200_200)
        .chain(300_001..=300_200)
        .chain(400_001..=400_200)
        .chain(500_001..=500_200)
        .map(|x| x as i64)
        .sum();
    assert_eq!(sum_rows[0][0], Value::BigInt(want_sum), "checksum-style aggregate after restart");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn r03_auto_checkpoint_keeps_wal_bounded() {
    let dir = temp_dir("r03auto");
    // 段 4 MiB、阈值 2 MiB:超过阈值必须在提交返回前于排他闩内做检查点。
    let db = Database::open_with_config(&dir, r03_config(8 * 1024 * 1024, 4 * 1024 * 1024, 2 * 1024 * 1024)).expect("open r03 auto");
    let mut s = db.session().unwrap();
    must_exec(&mut s, "CREATE TABLE AUTO_T (id BIGINT PRIMARY KEY, payload TEXT)");
    let mut peak = 0u64;
    let mut samples = Vec::new();
    for round in 0..12u64 {
        s.begin().expect("begin auto txn");
        for i in 0..200u64 {
            let id = round * 200 + i + 1;
            must_exec(&mut s, &format!("INSERT INTO AUTO_T VALUES ({id}, {})", sql_quote(&row_payload(R03_SEED, id, 1500))));
        }
        s.commit().expect("commit auto txn");
        let w = WalView::load(&dir);
        peak = peak.max(w.total_bytes());
        samples.push(w.total_bytes());
        assert!(
            w.total_bytes() < 6 * 1024 * 1024,
            "R03: WAL reached {} bytes although wal_checkpoint_threshold_bytes = 2 MiB (samples {:?})",
            w.total_bytes(),
            samples
        );
    }
    println!("EVIDENCE R03 auto-checkpoint samples {samples:?} peak {peak}");
    assert_eq!(
        scalar(&mut s, "SELECT COUNT(*) FROM AUTO_T"),
        Value::BigInt(2400),
        "all rows must survive automatic checkpointing"
    );
    assert_eq!(
        scalar(&mut s, "SELECT SUM(id) FROM AUTO_T"),
        Value::BigInt((1..=2400u64).map(|x| x as i64).sum()),
        "ids must be intact after automatic checkpoints"
    );
    // 全表逐行比对 payload(比抽查更强:任何被自动检查点破坏的行都会暴露)。
    let (all, st_all) = must_select(&mut s, "SELECT id, payload FROM AUTO_T");
    assert_eq!(all.len(), 2400, "full scan row count after auto checkpoints");
    let mut mismatch = 0;
    for r in &all {
        let id = match &r[0] {
            Value::BigInt(v) => *v as u64,
            other => panic!("unexpected id value {other:?}"),
        };
        if r[1] != Value::Text(row_payload(R03_SEED, id, 1500)) {
            mismatch += 1;
        }
    }
    println!("EVIDENCE R03 auto: full-scan verified {} rows, pages_read={}", all.len(), st_all.pages_read);
    assert_eq!(mismatch, 0, "R03: {mismatch} payloads differ after automatic checkpointing");
    let wal = WalView::load(&dir);
    println!("EVIDENCE R03 auto: final segments {:?}, checkpoint records {}", wal.segment_ids(), wal.records.iter().filter(|r| r.kind == RECORD_CHECKPOINT).count());
    let _ = fs::remove_dir_all(&dir);
}

// ===========================================================================
// R06 — 冲突与资源生命周期
// ===========================================================================
//
// 规格依据:PRODUCT_REQUIREMENTS_V1 §R06、spec/v1/api.md §2 错误分类表、
// spec/v1/transactions.md 闩契约。冻结口径:
//   * 锁等待有界 → LockTimeout(状态影响:无,事务未开始),不死锁;
//   * 会话 Drop / 事务关闭 → 回滚;
//   * 第二进程 open 同一目录 → DatabaseBusy;
//   * 约束/资源错误不得破坏后续事务(ResourceLimit → 回滚当前事务,Io 才进故障态)。

/// R06 子进程:第二进程 open / 独立进程续写。
#[test]
fn acc_r06_child() {
    let Ok(mode) = std::env::var("GEEKDB_ACC_MODE") else {
        return; // 常规 cargo test 运行:占位通过。
    };
    let dir = PathBuf::from(std::env::var("GEEKDB_ACC_DIR").expect("GEEKDB_ACC_DIR"));
    let rows: u64 = std::env::var("GEEKDB_ACC_ROWS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let table = std::env::var("GEEKDB_ACC_TABLE").unwrap_or_else(|_| "L_TABLE".into());
    match mode.as_str() {
        // 期望:父进程仍持有库 → open 必须失败为 DatabaseBusy。
        "busy" => match Database::open(&dir) {
            Ok(_) => println!("R06-OPEN=Ok"),
            Err(e) => println!("R06-OPEN={}", err_tag(&e)),
        },
        // 期望:父进程已释放 → open 成功并写入 rows 行,证明锁不是陈旧残留。
        "write" => {
            match Database::open(&dir) {
                Ok(db) => {
                    println!("R06-OPEN=Ok");
                    let mut s = db.session().unwrap();
                    for id in 0..rows {
                        let key = 900_000 + id;
                        match s.execute(&format!("INSERT INTO {table} VALUES ({key}, 'r06-{key}')")) {
                            Ok(_) => {}
                            Err(e) => {
                                println!("R06-INSERT-ERR={}", err_tag(&e));
                                return;
                            }
                        }
                    }
                    println!("R06-CHILD-INSERTED={rows}");
                }
                Err(e) => println!("R06-OPEN={}", err_tag(&e)),
            }
        }
        other => panic!("unknown R06 child mode {other}"),
    }
}

fn err_tag(e: &DbError) -> String {
    match e {
        DbError::DatabaseBusy => "DatabaseBusy".into(),
        DbError::LockTimeout => "LockTimeout".into(),
        DbError::ResourceLimit(_) => "ResourceLimit".into(),
        DbError::PageCorrupted(_) => "PageCorrupted".into(),
        DbError::WalCorrupted(_) => "WalCorrupted".into(),
        DbError::UniqueViolation { .. } => "UniqueViolation".into(),
        DbError::PrimaryKeyViolation { .. } => "PrimaryKeyViolation".into(),
        DbError::ReadOnlyTransaction => "ReadOnlyTransaction".into(),
        other => format!("{other:?}"),
    }
}

fn child_lines(child: &mut std::process::Child) -> (Vec<String>, Option<std::process::ExitStatus>) {
    let out = child.stdout.take().expect("stdout");
    let lines = std::io::BufRead::lines(std::io::BufReader::new(out)).collect::<Vec<_>>();
    let status = child.wait().expect("wait child");
    (lines.into_iter().map(|l| l.expect("read line")).collect(), Some(status))
}

#[test]
fn r06_lock_timeout_session_lifecycle_and_busy() {
    let dir = temp_dir("r06");
    let lock_ms = 300u64;
    let db = Database::open_with_config(
        &dir,
        r03_config(8 * 1024 * 1024, 16 * 1024 * 1024, lock_ms),
    )
    .expect("open r06");
    let mut a = db.session().unwrap();
    must_exec(&mut a, "CREATE TABLE L_TABLE (id BIGINT PRIMARY KEY, v BIGINT)");

    // --- 1. 写者持闩期间,其他会话的等待必须有界并返回 LockTimeout,且事务未开始。
    a.begin().expect("writer begin");
    for id in 1..=10u64 {
        must_exec(&mut a, &format!("INSERT INTO L_TABLE VALUES ({id}, {id})"));
    }
    let mut b = db.session().unwrap();
    let t = Instant::now();
    let begin_err = b.begin().expect_err("writer-vs-writer must time out");
    let begin_wait = t.elapsed();
    println!("EVIDENCE R06 lock: second writer begin -> {} after {begin_wait:?}", err_tag(&begin_err));
    assert!(matches!(begin_err, DbError::LockTimeout), "R06: contending writer must get LockTimeout, got {begin_err:?}");
    assert!(begin_wait >= std::time::Duration::from_millis(lock_ms - 50), "R06: LockTimeout must wait roughly lock_timeout ({lock_ms} ms), waited {begin_wait:?}");
    assert!(begin_wait < std::time::Duration::from_millis(lock_ms + 5_000), "R06: LockTimeout must be bounded, waited {begin_wait:?}");
    assert!(!b.in_transaction(), "R06: api.md — LockTimeout 状态影响为「无,事务未开始」");

    let t = Instant::now();
    let read_err = b.begin_read().expect_err("reader must wait behind the writer latch");
    let read_wait = t.elapsed();
    println!("EVIDENCE R06 lock: reader begin_read -> {} after {read_wait:?}", err_tag(&read_err));
    assert!(matches!(read_err, DbError::LockTimeout), "R06: reader behind a writer must get LockTimeout, got {read_err:?}");
    assert!(!b.in_transaction(), "R06: failed begin_read must leave the session outside any transaction");

    let sel_err = select_rows(&mut b, "SELECT COUNT(*) FROM L_TABLE").expect_err("read must also wait for the exclusive latch");
    println!("EVIDENCE R06 lock: plain SELECT under writer -> {}", err_tag(&sel_err));
    assert!(matches!(sel_err, DbError::LockTimeout), "R06: a statement needing the latch must fail with LockTimeout, got {sel_err:?}");

    // 写者提交后,等待者必须立刻可用(无死锁、无残留状态)。
    a.commit().expect("writer commit");
    let t = Instant::now();
    b.begin().expect("R06: latch must be free after the writer committed");
    let after = t.elapsed();
    b.rollback().unwrap();
    println!("EVIDENCE R06 lock: begin after commit succeeded in {after:?}");
    assert!(after < std::time::Duration::from_millis(2_000), "R06: post-commit begin must not stall, took {after:?}");
    assert_eq!(scalar(&mut b, "SELECT COUNT(*) FROM L_TABLE"), Value::BigInt(10), "committed rows must be visible");

    // --- 2. 会话 Drop → 未提交事务必须回滚并释放闩。
    let drop_ms = 250u64;
    let mut c = db.session().unwrap();
    c.begin().expect("c begin");
    must_exec(&mut c, "INSERT INTO L_TABLE VALUES (500, 500)");
    must_exec(&mut c, "INSERT INTO L_TABLE VALUES (501, 501)");
    let pending = scalar_in(&mut c, "SELECT COUNT(*) FROM L_TABLE");
    assert_eq!(pending, 12, "uncommitted rows must be visible inside their own transaction");
    drop(c);
    let t = Instant::now();
    let mut d = db.session().unwrap();
    d.begin().expect("R06: session Drop must release the exclusive latch");
    d.rollback().unwrap();
    println!("EVIDENCE R06 lifecycle: begin after dropped writer session took {:?}", t.elapsed());
    assert_eq!(
        scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE"),
        Value::BigInt(10),
        "R06: rows of a dropped (uncommitted) transaction must be rolled back"
    );
    assert_eq!(scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE WHERE id >= 500"), Value::BigInt(0), "dropped txn rows must be invisible");
    let _ = drop_ms;

    // --- 3. 显式 ROLLBACK 同样回滚,且会话可继续。
    d.begin().expect("begin for rollback");
    must_exec(&mut d, "INSERT INTO L_TABLE VALUES (600, 600)");
    d.rollback().expect("explicit rollback");
    assert_eq!(scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE"), Value::BigInt(10), "R06: ROLLBACK must undo the transaction");
    assert!(!d.in_transaction(), "rollback must end the transaction");
    must_exec(&mut d, "INSERT INTO L_TABLE VALUES (700, 700)");
    assert_eq!(scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE"), Value::BigInt(11), "session must stay usable after rollback");

    // --- 4. 错误不得破坏后续事务:唯一/主键违例、只读事务、脚本中断。
    let dup = d.execute("INSERT INTO L_TABLE VALUES (700, 777)").expect_err("duplicate primary key must fail");
    println!("EVIDENCE R06 error class after duplicate pk: {}", err_tag(&dup));
    assert!(matches!(dup, DbError::UniqueViolation { .. } | DbError::PrimaryKeyViolation { .. }), "R06: duplicate key must be a constraint error, got {dup:?}");
    assert_eq!(scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE"), Value::BigInt(11), "violating statement must not change committed data");
    must_exec(&mut d, "INSERT INTO L_TABLE VALUES (800, 800)");
    assert_eq!(scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE"), Value::BigInt(12), "R06: same session must keep working after an error");

    d.begin_read().expect("begin_read");
    let ro = d.execute("INSERT INTO L_TABLE VALUES (900, 900)").expect_err("write inside a read-only transaction must be rejected");
    println!("EVIDENCE R06 read-only write -> {}", err_tag(&ro));
    assert!(matches!(ro, DbError::ReadOnlyTransaction), "R06: api.md — begin_read 内写 → ReadOnlyTransaction, got {ro:?}");
    assert!(d.in_transaction(), "api.md — ReadOnlyTransaction 只拒绝语句,事务保持");
    assert_eq!(scalar_in(&mut d, "SELECT COUNT(*) FROM L_TABLE"), 12, "read-only transaction must still read");
    d.commit().expect("read-only transaction must still commit cleanly");

    // 多行语句的违例必须整句回滚(冻结分类:语句回滚)。
    let multi = d.execute("INSERT INTO L_TABLE VALUES (801, 1), (802, 2), (800, 3)").expect_err("duplicate inside a multi-row statement must fail");
    println!("EVIDENCE R06 multi-row violation -> {}", err_tag(&multi));
    assert_eq!(
        scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE"),
        Value::BigInt(12),
        "R06: a failing multi-row statement must leave no partial rows"
    );
    // api.md §1:execute_script 执行期首错即停,之前语句保持生效,之后语句不执行。
    let script_res = d.execute_script("INSERT INTO L_TABLE VALUES (810, 1); INSERT INTO L_TABLE VALUES (810, 2); INSERT INTO L_TABLE VALUES (811, 3);");
    println!("EVIDENCE R06 script with a violation -> {}", match &script_res { Ok(_) => "Ok".into(), Err(e) => err_tag(&e) });
    let count_after_script = scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE");
    println!("EVIDENCE R06 count after script = {count_after_script:?}");
    assert!(matches!(script_res, Err(DbError::PrimaryKeyViolation { .. })), "R06: api.md — script must report the first violating statement as PrimaryKeyViolation, got {script_res:?}");
    assert_eq!(count_after_script, Value::BigInt(13), "R06: execute_script stops at the first error and keeps only statements before it (810 once)");
    assert_eq!(scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE WHERE id = 810"), Value::BigInt(1), "the valid statement before the violation must stay applied");
    assert_eq!(scalar(&mut d, "SELECT COUNT(*) FROM L_TABLE WHERE id = 811"), Value::BigInt(0), "statements after the first error must not be executed");

    // --- 5. 第二进程打开同一目录必须 DatabaseBusy;释放后必须可 open 并续写。
    let out = run_r06_child("busy", &dir, 0, "L_TABLE");
    println!("EVIDENCE R06 second process open: {out:?}");
    assert_eq!(out.first().map(|s| s.as_str()), Some("R06-OPEN=DatabaseBusy"), "R06: a second process must get DatabaseBusy while the first holds the directory");

    // --- 6. ResourceLimit 撞池上限:回滚当前事务,库必须可重试。
    drop(d);
    drop(a);
    drop(b);
    drop(db);
    let tight = temp_dir("r06tight");
    let db2 = Database::open_with_config(&tight, v1_config(1024 * 1024)).expect("open tight");
    let mut t1 = db2.session().unwrap();
    must_exec(&mut t1, "CREATE TABLE BIG_T (id BIGINT PRIMARY KEY, payload TEXT)");
    let mut resource_err = None;
    t1.begin().expect("begin big txn");
    for i in 0..400u64 {
        let sql = format!("INSERT INTO BIG_T VALUES ({}, {})", 1_000 + i, sql_quote(&row_payload(R06_SEED, i, 2000)));
        if let Err(e) = t1.execute(&sql) {
            resource_err = Some(e);
            break;
        }
    }
    let tag = resource_err.as_ref().map(err_tag).unwrap_or_default();
    println!("EVIDENCE R06 1 MiB pool, 800 KiB txn -> {tag}");
    if let Some(e) = &resource_err {
        assert!(matches!(e, DbError::ResourceLimit(_)), "R06: oversize transaction must hit ResourceLimit, got {e:?}");
    }
    let _ = t1.rollback();
    assert_eq!(scalar(&mut t1, "SELECT COUNT(*) FROM BIG_T"), Value::BigInt(0), "R06: rolled-back oversize transaction must leave no data");
    must_exec(&mut t1, "BEGIN");
    for i in 0..20u64 {
        must_exec(&mut t1, &format!("INSERT INTO BIG_T VALUES ({}, {})", 50_000 + i, sql_quote(&row_payload(R06_SEED, i, 100))));
    }
    t1.commit().expect("R06: retry with a small transaction must succeed after ResourceLimit");
    assert_eq!(scalar(&mut t1, "SELECT COUNT(*) FROM BIG_T"), Value::BigInt(20), "retry must persist its own rows");
    db2.checkpoint().expect("checkpoint after resource error");
    drop(t1);
    drop(db2);
    let out = run_r06_child("write", &tight, 5, "BIG_T");
    println!("EVIDENCE R06 after close, fresh process: {out:?}");
    assert!(out.iter().any(|l| l == "R06-OPEN=Ok"), "R06: the directory must be openable by a new process after the owner closed it");
    assert!(out.iter().any(|l| l == "R06-CHILD-INSERTED=5"), "second process must be able to write: {out:?}");
    let db3 = Database::open(&tight).expect("reopen");
    let mut s3 = db3.session().unwrap();
    assert_eq!(scalar(&mut s3, "SELECT COUNT(*) FROM BIG_T"), Value::BigInt(25), "rows written by the second process must be durable");
    let _ = fs::remove_dir_all(&tight);

    // --- 7. ≥8 会话真实并发写:全部成功、无死锁、计数精确。
    let conc = temp_dir("r06conc");
    let db4 = std::sync::Arc::new(Database::open_with_config(&conc, r03_config(8 * 1024 * 1024, 16 * 1024 * 1024, 20_000)).expect("open conc"));
    let mut s0 = db4.session().unwrap();
    must_exec(&mut s0, "CREATE TABLE C_TABLE (id BIGINT PRIMARY KEY, worker BIGINT)");
    drop(s0);
    let mut handles = Vec::new();
    for w in 0..8u64 {
        let dbx = std::sync::Arc::clone(&db4);
        handles.push(std::thread::spawn(move || {
            let mut sx = dbx.session().expect("session");
            let mut done = 0u64;
            for round in 0..10u64 {
                sx.begin().expect("R06: concurrent writer must not deadlock or time out");
                for j in 0..5u64 {
                    let id = w * 1000 + round * 5 + j + 1;
                    must_exec(&mut sx, &format!("INSERT INTO C_TABLE VALUES ({id}, {w})"));
                }
                sx.commit().expect("concurrent commit");
                done += 5;
            }
            done
        }));
    }
    let mut total = 0u64;
    for h in handles {
        total += h.join().expect("concurrent writer thread panicked");
    }
    assert_eq!(total, 400, "sanity: 8 workers x 10 txns x 5 rows");
    let mut s1 = db4.session().unwrap();
    assert_eq!(scalar(&mut s1, "SELECT COUNT(*) FROM C_TABLE"), Value::BigInt(400), "R06: all concurrent transactions must be durable, no lost update");
    assert_eq!(scalar(&mut s1, "SELECT COUNT(*) FROM C_TABLE WHERE worker = 3"), Value::BigInt(50), "each worker's own writes must be intact");
    db4.checkpoint().expect("checkpoint after concurrent load");
    drop(s1);
    drop(db4);
    let db5 = Database::open(&conc).expect("reopen concurrent db");
    let mut s5 = db5.session().unwrap();
    assert_eq!(scalar(&mut s5, "SELECT COUNT(*) FROM C_TABLE"), Value::BigInt(400), "concurrent result must survive restart");
    let _ = fs::remove_dir_all(&conc);
    let _ = fs::remove_dir_all(&dir);
}

fn run_r06_child(mode: &str, dir: &Path, rows: u64, table: &str) -> Vec<String> {
    let mut child = spawn_child(
        "acc_r06_child",
        &[
            ("GEEKDB_ACC_MODE", mode.to_string()),
            ("GEEKDB_ACC_DIR", dir.to_string_lossy().into_owned()),
            ("GEEKDB_ACC_ROWS", rows.to_string()),
            ("GEEKDB_ACC_TABLE", table.to_string()),
        ],
    );
    let (lines, status) = child_lines(&mut child);
    let ran_one = lines.iter().any(|l| l.contains("1 passed"));
    let status = status.expect("child status");
    assert!(ran_one, "R06 child must actually run the test (got {lines:?})");
    if mode == "busy" {
        return lines.into_iter().filter(|l| l.starts_with("R06-")).collect();
    }
    assert!(status.success(), "R06 child ({mode}) must exit successfully, got {status}: {:?}", lines);
    lines.into_iter().filter(|l| l.starts_with("R06-")).collect()
}

// ===========================================================================
// R04 —— 崩溃与损坏恢复
// ===========================================================================
//
// 冻结名单(spec/v1/acceptance-map.md)把 R04 的测试入口定为 `tests/v1_recovery.rs`,
// 命令 `cargo test --test v1_recovery --features failpoints`。为避免两份矩阵漂移,这里
// 以 `#[path]` 模块方式并入同一份实现:同一矩阵既能在 R04 自己的命令(debug)下运行,
// 也能在 R01/R02/R03 的 release 命令下复跑一遍。
//
// 进程中断 != 真实掉电,详见 v1_recovery.rs 顶部声明。

#[path = "v1_recovery.rs"]
mod r04_recovery;
