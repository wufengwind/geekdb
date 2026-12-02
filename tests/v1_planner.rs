use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::v1::{Database, OutcomeKind};
use geekdb::Value;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-planner-{}-{}-{label}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test directory");
        TempDir(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn int(value: i64) -> Value {
    Value::BigInt(value)
}

fn explain(database: &Database, sql: &str) -> String {
    let mut session = database.session().expect("EXPLAIN session");
    let outcome = session.execute(&format!("EXPLAIN {sql}")).expect("EXPLAIN");
    assert_eq!(outcome.kind, OutcomeKind::Explain);
    assert!(outcome.rows.is_empty());
    assert_eq!(outcome.stats, Default::default());
    outcome.explain.expect("EXPLAIN text")
}

#[test]
fn secondary_index_is_the_executed_path_and_reduces_real_io_and_rows() {
    let dir = TempDir::new("index-stats");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("setup session");
    session
        .execute("CREATE TABLE metrics (id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)")
        .expect("create metrics");
    let payload = "x".repeat(96);
    let values = (1..=2048i64)
        .map(|id| format!("({id}, {}, 'payload-{id}-{payload}')", id * 10))
        .collect::<Vec<_>>()
        .join(",");
    session
        .execute(&format!("INSERT INTO metrics VALUES {values}"))
        .expect("populate metrics");

    let sql = "SELECT id FROM metrics WHERE grp = 70 ORDER BY id";
    let full_plan = explain(&database, sql);
    assert!(full_plan.contains("Scan table=metrics"), "{full_plan}");
    assert!(!full_plan.contains("IndexScan"), "{full_plan}");
    assert!(
        full_plan.contains("columns=[0, 1]"),
        "id and grp are required, payload must be pruned: {full_plan}"
    );
    let full = session.execute(sql).expect("full scan query");
    assert_eq!(full.rows, vec![vec![int(7)]]);
    assert_eq!(full.stats.rows_visited, 2048);
    assert_eq!(full.stats.rows_returned, 1);

    session
        .execute("CREATE INDEX metrics_grp ON metrics(grp)")
        .expect("create secondary index");
    let index_plan = explain(&database, sql);
    assert!(
        index_plan.contains("IndexScan table=metrics index=metrics_grp"),
        "{index_plan}"
    );
    assert!(index_plan.contains("columns=[0, 1]"), "{index_plan}");

    // This is the same SQL and expected row as the full scan above. The plan
    // text alone is insufficient: execution must actually read fewer pages and
    // visit fewer rows through the secondary index plus row-tree lookup.
    let indexed = session.execute(sql).expect("indexed query");
    assert_eq!(indexed.rows, full.rows);
    assert_eq!(indexed.stats.rows_returned, 1);
    assert_eq!(indexed.stats.rows_visited, 1);
    assert!(indexed.stats.pages_read > 0);
    assert!(
        indexed.stats.pages_read * 5 < full.stats.pages_read,
        "index pages={} must be <20% of full-scan pages={} ({index_plan})",
        indexed.stats.pages_read,
        full.stats.pages_read
    );
}

#[test]
fn primary_unique_and_nonunique_access_choices_match_returned_rows() {
    let dir = TempDir::new("index-choice");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE choice (id BIGINT PRIMARY KEY, u BIGINT UNIQUE, v BIGINT); \
             CREATE INDEX choice_v ON choice(v); \
             INSERT INTO choice VALUES (1, 10, 100), (2, 20, 200);",
        )
        .expect("index-choice fixture");

    let primary = "SELECT id FROM choice WHERE id = 1 AND u = 10 AND v = 100";
    let plan = explain(&database, primary);
    assert!(plan.contains("index=PRIMARY_KEY"), "{plan}");
    assert!(!plan.contains("index=choice_"), "{plan}");
    let result = session.execute(primary).expect("primary-key lookup");
    assert_eq!(result.rows, vec![vec![int(1)]]);
    assert_eq!(result.stats.rows_visited, 1);

    let unique = "SELECT id FROM choice WHERE u = 20 AND v = 200";
    let plan = explain(&database, unique);
    assert!(plan.contains("index=choice_u_unique"), "{plan}");
    assert!(!plan.contains("index=choice_v "), "{plan}");
    assert_eq!(
        session.execute(unique).expect("unique-index lookup").rows,
        vec![vec![int(2)]]
    );

    let nonunique = "SELECT id FROM choice WHERE v = 100";
    let plan = explain(&database, nonunique);
    assert!(plan.contains("index=choice_v"), "{plan}");
    assert_eq!(
        session
            .execute(nonunique)
            .expect("non-unique-index lookup")
            .rows,
        vec![vec![int(1)]]
    );

    let range = "SELECT id FROM choice WHERE id >= 1 AND id < 2";
    let plan = explain(&database, range);
    assert!(plan.contains("index=PRIMARY_KEY"), "{plan}");
    assert!(plan.contains("start=Included"), "{plan}");
    assert!(plan.contains("end=Excluded"), "{plan}");
    let result = session.execute(range).expect("primary-key range");
    assert_eq!(result.rows, vec![vec![int(1)]]);
    assert_eq!(result.stats.rows_visited, 1);
}

#[test]
fn join_explain_exposes_safe_pushdown_without_changing_left_join_semantics() {
    let dir = TempDir::new("join-pushdown");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE fact (id BIGINT PRIMARY KEY, dim_id BIGINT, payload TEXT); \
             CREATE TABLE dim (id BIGINT PRIMARY KEY, name TEXT, payload TEXT); \
             CREATE INDEX dim_name ON dim(name); \
             INSERT INTO fact VALUES (1, 1, 'f1'), (2, 2, 'f2'), (3, NULL, 'f3'); \
             INSERT INTO dim VALUES (1, 'x', 'd1'), (2, 'y', 'd2');",
        )
        .expect("join fixture");

    let inner = "SELECT f.id FROM fact AS f JOIN dim AS d ON f.dim_id = d.id \
                 WHERE f.id >= 2 AND d.name = 'y' ORDER BY f.id";
    let plan = explain(&database, inner);
    let join = plan
        .lines()
        .position(|line| line.contains("Join kind=INNER"))
        .expect("inner Join node");
    let right_filter = plan
        .lines()
        .position(|line| line.contains("Filter") && line.contains("s1.c1"))
        .expect("right local Filter");
    assert!(join < right_filter, "right predicate belongs below JOIN: {plan}");
    assert!(plan.contains("IndexScan table=fact index=PRIMARY_KEY"), "{plan}");
    assert!(plan.contains("IndexScan table=dim index=dim_name"), "{plan}");
    assert_eq!(plan.matches("columns=[0, 1]").count(), 2, "{plan}");
    assert!(!plan.contains("columns=[0, 1, 2]"), "{plan}");
    assert_eq!(
        session.execute(inner).expect("pushed INNER JOIN").rows,
        vec![vec![int(2)]]
    );

    let left_where = "SELECT f.id, d.name FROM fact AS f \
                      LEFT JOIN dim AS d ON f.dim_id = d.id \
                      WHERE d.name = 'x' ORDER BY f.id";
    let plan = explain(&database, left_where);
    let join = plan
        .lines()
        .position(|line| line.contains("Join kind=LEFT"))
        .expect("left Join node");
    let right_filter = plan
        .lines()
        .position(|line| line.contains("Filter") && line.contains("s1.c1"))
        .expect("residual right predicate");
    assert!(
        right_filter < join,
        "right WHERE predicate must stay above LEFT JOIN: {plan}"
    );
    assert!(plan.contains("Scan table=dim"), "{plan}");
    assert!(!plan.contains("IndexScan table=dim"), "{plan}");
    assert_eq!(
        session.execute(left_where).expect("LEFT JOIN WHERE").rows,
        vec![vec![int(1), Value::Text("x".into())]]
    );

    let left_on = "SELECT f.id, d.name FROM fact AS f \
                   LEFT JOIN dim AS d ON f.dim_id = d.id AND d.name = 'x' \
                   ORDER BY f.id";
    let plan = explain(&database, left_on);
    assert!(plan.contains("Join kind=LEFT"), "{plan}");
    assert!(plan.contains("s1.c1 = 'x'"), "{plan}");
    assert_eq!(
        session.execute(left_on).expect("LEFT JOIN ON").rows,
        vec![
            vec![int(1), Value::Text("x".into())],
            vec![int(2), Value::Null],
            vec![int(3), Value::Null],
        ]
    );
}
