# SEC Filing Downloader - Hybrid Rust + Python

A high-performance SEC 10-K and 10-Q filing downloader using the **hybrid approach**: Rust for fast concurrent downloads, Python for flexible data analysis.

## Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                      SEC Filing System                          │
├─────────────────────────────────────────────────────────────────┤
│                                                                 │
│  ┌─────────────────────┐         ┌─────────────────────┐       │
│  │   Rust Downloader   │         │   Python Analysis   │       │
│  │   (sec-downloader)  │         │   (analysis.py)     │       │
│  ├─────────────────────┤         ├─────────────────────┤       │
│  │ • Async/concurrent  │         │ • pandas DataFrames │       │
│  │ • Rate limiting     │         │ • Search & filter   │       │
│  │ • 10 req/sec        │         │ • Compare tickers   │       │
│  │ • Memory efficient  │         │ • Export CSV/Excel  │       │
│  │ • Progress bars     │         │ • Keyword analysis  │       │
│  └──────────┬──────────┘         └──────────┬──────────┘       │
│             │                               │                   │
│             │      ┌──────────────┐         │                   │
│             └─────►│  SQLite DB   │◄────────┘                   │
│                    │ sec_filings  │                             │
│                    │    .db       │                             │
│                    └──────────────┘                             │
│                                                                 │
└─────────────────────────────────────────────────────────────────┘
```

## Features

### Rust Downloader
- **Concurrent downloads** with async/await (tokio)
- **Automatic rate limiting** (10 requests/sec per SEC guidelines)
- **CIK lookup** from ticker symbols
- **Progress bars** for download status
- **Duplicate prevention** - won't re-download existing filings
- **Text extraction** from HTML filings
- **CLI interface** with multiple commands

### Python Analyzer
- **pandas integration** for data analysis
- **Keyword search** across filings
- **Ticker comparison** statistics
- **Filing size analysis** with trends
- **CSV export** for further analysis
- **Recent filings** discovery

## Installation

### Rust Downloader

```bash
# Build the downloader
cd sec-filing-downloader
cargo build --release

# Binary will be at: target/release/sec-downloader
```

### Python Analysis Tools

```bash
# Install Python dependencies
pip install -r requirements.txt
```

## Quick Start

### 1. Download Filings (Rust)

```bash
# Download 10-K and 10-Q filings for a single ticker
./target/release/sec-downloader download AAPL

# Download for multiple tickers
./target/release/sec-downloader download AAPL,MSFT,GOOGL,NVDA

# Download specific form types
./target/release/sec-downloader download TSLA --forms 10-K

# Download more filings per ticker
./target/release/sec-downloader download BW --count 20

# Use your email for SEC User-Agent (recommended)
./target/release/sec-downloader --email your@email.com download AAPL
```

### 2. Query Filings (Rust)

```bash
# List recent filings
./target/release/sec-downloader query

# Filter by ticker
./target/release/sec-downloader query --ticker AAPL

# Filter by form type
./target/release/sec-downloader query --form 10-K

# Output as JSON
./target/release/sec-downloader query --ticker AAPL --output json

# Output as CSV
./target/release/sec-downloader query --output csv
```

### 3. Get Filing Content (Rust)

```bash
# View text content of a filing
./target/release/sec-downloader content 0000320193-24-000123

# Save HTML to file
./target/release/sec-downloader content 0000320193-24-000123 --format html --output apple_10k.html
```

### 4. Analyze with Python

```bash
# View database summary
python analysis.py summary

# Search for keywords in filings
python analysis.py search --keyword "revenue growth"
python analysis.py search --keyword "risk factors" --ticker AAPL

# Compare multiple tickers
python analysis.py compare AAPL MSFT GOOGL AMZN

# Export to CSV
python analysis.py export --ticker AAPL --output apple_filings.csv

# Find recent filings
python analysis.py recent --days 30

# Analyze filing sizes
python analysis.py sizes --ticker NVDA

# Count keyword mentions
python analysis.py mentions --keyword "artificial intelligence"
```

## CLI Reference

### Rust Downloader Commands

```
USAGE:
    sec-downloader [OPTIONS] <COMMAND>

OPTIONS:
    -d, --database <PATH>    SQLite database path [default: sec_filings.db]
    -e, --email <EMAIL>      Your email for SEC User-Agent header
    -h, --help               Print help
    -V, --version            Print version

COMMANDS:
    download    Download filings for one or more tickers
    query       Query downloaded filings
    content     Get full content of a specific filing
    stats       Show database statistics
    export      Export filings to files
```

### Python Analyzer Commands

```
USAGE:
    python analysis.py [--db PATH] <command> [options]

COMMANDS:
    summary              Show database summary statistics
    search               Search filings for keywords
    compare              Compare multiple tickers
    export               Export filings to CSV
    recent               Find recent filings
    sizes                Analyze filing sizes
    mentions             Count keyword mentions
```

## Database Schema

Both tools share the same SQLite database schema:

```sql
CREATE TABLE filings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ticker TEXT NOT NULL,
    cik TEXT NOT NULL,
    form_type TEXT NOT NULL,
    filing_date TEXT NOT NULL,
    period_end TEXT,
    accession_number TEXT UNIQUE NOT NULL,
    document_url TEXT NOT NULL,
    html_content TEXT,
    text_content TEXT,
    downloaded_at TEXT NOT NULL,
    file_size INTEGER
);

-- Indexes for fast queries
CREATE INDEX idx_ticker_form ON filings(ticker, form_type);
CREATE INDEX idx_filing_date ON filings(filing_date DESC);
CREATE INDEX idx_accession ON filings(accession_number);
```

## Example Workflows

### Research Workflow

```bash
# 1. Download filings for your watchlist
./target/release/sec-downloader download BW,NVDA,AMD,TSLA --count 10

# 2. View summary
python analysis.py summary

# 3. Search for specific topics
python analysis.py search --keyword "supply chain"
python analysis.py search --keyword "gross margin"

# 4. Compare companies
python analysis.py compare NVDA AMD

# 5. Export for spreadsheet analysis
python analysis.py export --output watchlist.csv
```

### Automated Data Collection

```bash
#!/bin/bash
# daily_download.sh - Run daily to collect new filings

TICKERS="AAPL,MSFT,GOOGL,AMZN,NVDA,META,TSLA"
DB_PATH="/data/sec_filings.db"

./target/release/sec-downloader \
    --database "$DB_PATH" \
    --email "your@email.com" \
    download "$TICKERS" \
    --count 5

# Generate daily report
python analysis.py --db "$DB_PATH" recent --days 1
```

### Python Integration

```python
import pandas as pd
import sqlite3

# Connect to the database populated by Rust downloader
conn = sqlite3.connect('sec_filings.db')

# Load filings into pandas
df = pd.read_sql_query("""
    SELECT ticker, form_type, filing_date,
           LENGTH(text_content) as content_length,
           file_size
    FROM filings
    WHERE form_type = '10-K'
    ORDER BY filing_date DESC
""", conn)

# Analyze
print(df.groupby('ticker').agg({
    'content_length': ['mean', 'max'],
    'file_size': 'sum'
}))

# Search for specific content
filings_with_ai = pd.read_sql_query("""
    SELECT ticker, form_type, filing_date, accession_number
    FROM filings
    WHERE text_content LIKE '%artificial intelligence%'
""", conn)
```

## Performance

### Rust Downloader
- Download 100 filings: ~20-30 seconds (with concurrent requests)
- Memory usage: ~20-50 MB
- Rate limited to 10 req/sec (SEC compliance)

### Compared to Pure Python
- 2-3x faster downloads (async concurrency)
- 4-5x lower memory usage
- Compile-time type safety

## SEC Guidelines

This tool follows SEC EDGAR guidelines:

1. **Rate Limiting**: Maximum 10 requests per second
2. **User-Agent**: Includes contact email (set with `--email`)
3. **Fair Access**: No aggressive scraping patterns

**Important**: Update the `--email` flag with your actual email address as required by SEC.

## Project Structure

```
sec-filing-downloader/
├── Cargo.toml           # Rust dependencies
├── src/
│   └── main.rs          # Rust downloader implementation
├── analysis.py          # Python analysis script
├── requirements.txt     # Python dependencies
└── README.md            # This file
```

## Troubleshooting

### CIK Lookup Fails
- Some tickers may not be found. Try the full company name or verify the ticker symbol.

### Rate Limit Errors
- The SEC may temporarily block IPs that exceed rate limits. Wait a few minutes and try again.

### Large Database
- HTML content can be large. Consider deleting old filings or storing only text content.

### Build Errors
- Ensure you have Rust 1.70+ installed
- Run `rustup update` to get the latest toolchain

## License

MIT

## Contributing

1. Fork the repository
2. Create a feature branch
3. Make your changes
4. Submit a pull request

## TODO / Future Enhancements

- [ ] Add 8-K filing support
- [ ] Parse specific sections (Item 1A Risk Factors, etc.)
- [ ] PostgreSQL backend option
- [ ] REST API server mode
- [ ] Webhook notifications for new filings
- [ ] Financial table extraction
- [ ] Integration with financial APIs
