#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExecStats {
    pub pages_read: u64,
    pub rows_visited: u64,
    pub rows_returned: u64,
}

impl ExecStats {
    pub fn merge(&mut self, other: &ExecStats) {
        self.pages_read += other.pages_read;
        self.rows_visited += other.rows_visited;
        self.rows_returned += other.rows_returned;
    }
}