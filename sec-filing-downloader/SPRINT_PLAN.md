# SEC Filing Downloader - Sprint Plan

> **Philosophy**: Simple, fast, reliable. No unnecessary abstractions.

---

## 📊 Project Overview

```
┌────────────────────────────────────────────────────────────┐
│                  SEC Filing Downloader                      │
├────────────────────────────────────────────────────────────┤
│  Rust Binary          │  Python Script      │  SQLite DB   │
│  ─────────────────    │  ──────────────     │  ──────────  │
│  • Download filings   │  • Analyze data     │  • Storage   │
│  • Rate limiting      │  • Search/filter    │  • Indexes   │
│  • CLI interface      │  • Export CSV       │  • Shared    │
└────────────────────────────────────────────────────────────┘
```

**Core Constraints**:
- Single Rust binary, no microservices
- Single Python script, no package complexity
- SQLite only, no external databases
- 10 req/sec rate limit (SEC requirement)

---

## 🏃 Sprint 1: Core Download Engine

**Goal**: Download a filing from SEC and store it in SQLite.

**Demo**: `cargo run -- download AAPL --count 1` stores one 10-K in database.

### Tasks

| ID | Task | Test/Validation |
|----|------|-----------------|
| 1.1 | **Database schema + connection** | `cargo test` - create in-memory DB, insert row, query it back |
| 1.2 | **CIK lookup from ticker** | `cargo test` - AAPL → 320193 (use cached company_tickers.json) |
| 1.3 | **Fetch filing metadata from SEC API** | `cargo test` - get 10-K metadata for known CIK |
| 1.4 | **Download filing HTML + extract text** | `cargo test` - download small filing, verify text extracted |
| 1.5 | **Store filing in database** | `cargo test` - full flow: ticker → download → stored |
| 1.6 | **Basic CLI: download command** | `cargo run -- download AAPL --count 1` works |

#### 1.1 Database schema + connection
```rust
// Single file: src/db.rs
pub struct Database { conn: Connection }

impl Database {
    pub fn new(path: &Path) -> Result<Self>;
    pub fn insert_filing(&self, filing: &Filing) -> Result<i64>;
    pub fn filing_exists(&self, accession: &str) -> bool;
    pub fn query_filings(&self, ticker: Option<&str>, form: Option<&str>, limit: usize) -> Vec<FilingSummary>;
    pub fn get_content(&self, accession: &str) -> Option<Filing>;
}
```

**Test**:
```rust
#[test]
fn test_db_roundtrip() {
    let db = Database::new_in_memory().unwrap();
    let id = db.insert_filing(&test_filing()).unwrap();
    assert!(db.filing_exists("test-accession"));
    let results = db.query_filings(Some("AAPL"), None, 10);
    assert_eq!(results.len(), 1);
}
```

#### 1.2 CIK lookup from ticker
```rust
// src/sec.rs
pub async fn get_cik(client: &Client, ticker: &str) -> Result<String>;
```

**Test**: Integration test against live SEC (or cached JSON fixture).

#### 1.3 Fetch filing metadata
```rust
pub async fn fetch_filings(
    client: &Client,
    cik: &str,
    forms: &[&str],
    count: usize
) -> Result<Vec<FilingMeta>>;
```

**Test**: Returns valid metadata with document URLs.

#### 1.4 Download + extract text
```rust
pub async fn download_filing(client: &Client, url: &str) -> Result<(String, String)>; // (html, text)
```

**Test**: HTML contains `<html>`, text is readable.

#### 1.5 Store in database
```rust
pub async fn download_and_store(db: &Database, meta: &FilingMeta) -> Result<DownloadResult>;
```

**Test**: Filing queryable after download.

#### 1.6 Basic CLI
```rust
// src/main.rs - keep it simple, single file CLI
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}
```

**Validation**: Run manually, check database has filing.

---

## 🏃 Sprint 2: Query & Rate Limiting

**Goal**: Query stored filings, respect SEC rate limits.

**Demo**: Download 10 filings with visible rate limiting, query them.

### Tasks

| ID | Task | Test/Validation |
|----|------|-----------------|
| 2.1 | **Rate limiter (10 req/sec)** | `cargo test` - 15 requests take ≥500ms |
| 2.2 | **CLI: query command** | `cargo run -- query --ticker AAPL` shows filings |
| 2.3 | **CLI: content command** | `cargo run -- content <accession>` prints text |
| 2.4 | **CLI: stats command** | `cargo run -- stats` shows counts |
| 2.5 | **Duplicate detection** | Re-running download skips existing filings |
| 2.6 | **Progress output** | Shows "Downloading AAPL 10-K (1/5)..." |

#### 2.1 Rate limiter
```rust
// Simple token bucket, no external crate needed for basic version
pub struct RateLimiter {
    last_request: Instant,
    min_interval: Duration, // 100ms for 10/sec
}

impl RateLimiter {
    pub async fn wait(&mut self) {
        let elapsed = self.last_request.elapsed();
        if elapsed < self.min_interval {
            tokio::time::sleep(self.min_interval - elapsed).await;
        }
        self.last_request = Instant::now();
    }
}
```

**Test**:
```rust
#[tokio::test]
async fn test_rate_limiter() {
    let mut rl = RateLimiter::new(10);
    let start = Instant::now();
    for _ in 0..15 { rl.wait().await; }
    assert!(start.elapsed() >= Duration::from_millis(500));
}
```

#### 2.2-2.4 CLI commands
```rust
enum Commands {
    Download { tickers: Vec<String>, forms: Vec<String>, count: usize },
    Query { ticker: Option<String>, form: Option<String>, limit: usize, output: OutputFormat },
    Content { accession: String, format: ContentFormat },
    Stats,
}
```

**Validation**: Run each command, verify output.

---

## 🏃 Sprint 3: Python Analysis

**Goal**: Python script to analyze downloaded filings.

**Demo**: `python analysis.py search --keyword "revenue"` finds matches.

### Tasks

| ID | Task | Test/Validation |
|----|------|-----------------|
| 3.1 | **Database reader class** | `pytest` - read filings from test DB |
| 3.2 | **Summary stats** | `python analysis.py summary` shows counts |
| 3.3 | **Keyword search** | `python analysis.py search -k "risk"` finds context |
| 3.4 | **Ticker comparison** | `python analysis.py compare AAPL MSFT` shows stats |
| 3.5 | **CSV export** | `python analysis.py export -o filings.csv` creates file |

#### 3.1 Database reader
```python
# analysis.py - single file, no package
class FilingsDB:
    def __init__(self, path="sec_filings.db"):
        self.conn = sqlite3.connect(path)
        self.conn.row_factory = sqlite3.Row

    def query(self, ticker=None, form=None, limit=100): ...
    def search(self, keyword, ticker=None): ...
    def stats(self): ...
```

**Test**:
```python
def test_query_filings(test_db):
    db = FilingsDB(test_db)
    results = db.query(ticker="AAPL")
    assert len(results) > 0
```

---

## 🏃 Sprint 4: Production Hardening

**Goal**: Handle errors gracefully, add robustness.

**Demo**: Download with network failures recovers, bad tickers show clear errors.

### Tasks

| ID | Task | Test/Validation |
|----|------|-----------------|
| 4.1 | **Retry on transient errors** | Mock 503, verify retry with backoff |
| 4.2 | **Clear error messages** | Bad ticker shows "Ticker not found: XYZ" |
| 4.3 | **Input validation** | Empty ticker rejected before API call |
| 4.4 | **Ctrl+C handling** | Graceful shutdown, partial results saved |
| 4.5 | **Large file handling** | Skip or warn on >50MB filings |
| 4.6 | **Logging** | `RUST_LOG=debug` shows detailed flow |

#### 4.1 Retry logic
```rust
async fn fetch_with_retry<T, F, Fut>(mut f: F, max_retries: u32) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T>>,
{
    let mut delay = Duration::from_secs(1);
    for attempt in 0..=max_retries {
        match f().await {
            Ok(v) => return Ok(v),
            Err(e) if is_transient(&e) && attempt < max_retries => {
                eprintln!("Retry {}/{} after {:?}", attempt + 1, max_retries, delay);
                tokio::time::sleep(delay).await;
                delay *= 2;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}
```

**Test**: Mock server returns 503 twice, then 200. Verify success.

#### 4.4 Ctrl+C handling
```rust
tokio::select! {
    result = download_all() => result,
    _ = tokio::signal::ctrl_c() => {
        eprintln!("\nInterrupted. Saving progress...");
        Ok(partial_results)
    }
}
```

---

## 📋 Task Template

```markdown
### TASK-X.Y: [Title]

**What**: One sentence description.

**Code Location**: `src/file.rs` or function name

**Acceptance Criteria**:
- [ ] Specific, testable criterion
- [ ] Another criterion

**Test**:
```rust
#[test]
fn test_something() {
    // test code
}
```

**Done when**: Test passes, code reviewed, committed.
```

---

## 📁 Final Project Structure

```
sec-filing-downloader/
├── Cargo.toml
├── src/
│   ├── main.rs      # CLI entry point + command handlers
│   ├── db.rs        # SQLite operations
│   ├── sec.rs       # SEC API client
│   └── utils.rs     # Rate limiter, text extraction
├── analysis.py      # Python analysis (single file)
├── requirements.txt # pandas only
└── README.md
```

**No**:
- No lib.rs (not a library)
- No modules directory (flat structure)
- No Python package (single script)
- No config files (CLI args only)
- No Docker (just a binary)

---

## ✅ Definition of Done

For each task:
1. Code written and compiles
2. Test written and passes
3. `cargo clippy` clean
4. Committed with descriptive message

For each sprint:
1. All tasks done
2. Demo scenario works end-to-end
3. No known bugs
4. README updated if needed

---

## 🚀 Quick Reference

### Sprint Summary

| Sprint | Focus | Key Deliverable |
|--------|-------|-----------------|
| 1 | Core Engine | Download and store one filing |
| 2 | Query + Rate Limit | Full CLI, SEC-compliant |
| 3 | Python Analysis | Search and export |
| 4 | Hardening | Production ready |

### Commands After Completion

```bash
# Rust downloader
sec-downloader download AAPL,MSFT,NVDA --count 10
sec-downloader query --ticker AAPL --output json
sec-downloader content 0000320193-24-000081
sec-downloader stats

# Python analysis
python analysis.py summary
python analysis.py search --keyword "revenue growth"
python analysis.py compare AAPL MSFT NVDA
python analysis.py export --output filings.csv
```

---

## 📊 Tracking Board

### Sprint 1: Core Download Engine
```
┌─────────────────────────────────────────────────────────────┐
│ TO DO          │ IN PROGRESS    │ DONE                      │
├─────────────────────────────────────────────────────────────┤
│ □ 1.1 DB       │                │                           │
│ □ 1.2 CIK      │                │                           │
│ □ 1.3 Metadata │                │                           │
│ □ 1.4 Download │                │                           │
│ □ 1.5 Store    │                │                           │
│ □ 1.6 CLI      │                │                           │
└─────────────────────────────────────────────────────────────┘
```

### Sprint 2: Query & Rate Limiting
```
┌─────────────────────────────────────────────────────────────┐
│ TO DO          │ IN PROGRESS    │ DONE                      │
├─────────────────────────────────────────────────────────────┤
│ □ 2.1 Rate lim │                │                           │
│ □ 2.2 Query    │                │                           │
│ □ 2.3 Content  │                │                           │
│ □ 2.4 Stats    │                │                           │
│ □ 2.5 Dedup    │                │                           │
│ □ 2.6 Progress │                │                           │
└─────────────────────────────────────────────────────────────┘
```

### Sprint 3: Python Analysis
```
┌─────────────────────────────────────────────────────────────┐
│ TO DO          │ IN PROGRESS    │ DONE                      │
├─────────────────────────────────────────────────────────────┤
│ □ 3.1 DB class │                │                           │
│ □ 3.2 Summary  │                │                           │
│ □ 3.3 Search   │                │                           │
│ □ 3.4 Compare  │                │                           │
│ □ 3.5 Export   │                │                           │
└─────────────────────────────────────────────────────────────┘
```

### Sprint 4: Production Hardening
```
┌─────────────────────────────────────────────────────────────┐
│ TO DO          │ IN PROGRESS    │ DONE                      │
├─────────────────────────────────────────────────────────────┤
│ □ 4.1 Retry    │                │                           │
│ □ 4.2 Errors   │                │                           │
│ □ 4.3 Validate │                │                           │
│ □ 4.4 Ctrl+C   │                │                           │
│ □ 4.5 Large    │                │                           │
│ □ 4.6 Logging  │                │                           │
└─────────────────────────────────────────────────────────────┘
```
