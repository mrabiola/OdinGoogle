# SEC Financial Analyzer - Sprint Plan

## Vision
A cloud-native SEC filing analyzer with a Bloomberg-style terminal UI. Query any ticker, pull 10-K/10-Q filings, parse financial data, and display comprehensive reports.

---

## Tech Stack (Simple & Cloud-Native)

| Layer | Choice | Why |
|-------|--------|-----|
| **Backend** | Python + FastAPI | Fast dev, great financial libs, async support |
| **Database** | SQLite (dev) / PostgreSQL (prod) | Simple, portable, easy cloud deploy |
| **Frontend** | HTML + CSS + Vanilla JS | Terminal UI doesn't need frameworks |
| **Container** | Docker + docker-compose | Build, test, ship anywhere |
| **SEC Data** | EDGAR API | Free, official, comprehensive |

---

## Architecture

```
┌─────────────────────────────────────────────────────────────┐
│                 BLOOMBERG-STYLE TERMINAL UI                  │
│  ┌─────────────┐ ┌─────────────────┐ ┌───────────────────┐  │
│  │   TICKER    │ │  FILING LIST    │ │  FINANCIAL DATA   │  │
│  │   INPUT     │ │  10-K / 10-Q    │ │  PARSED METRICS   │  │
│  │   [AAPL]    │ │  > 2024-01-15   │ │  Revenue: $XXX    │  │
│  │             │ │    2023-10-28   │ │  Net Income: $XX  │  │
│  └─────────────┘ └─────────────────┘ └───────────────────┘  │
│  ┌──────────────────────────────────────────────────────┐   │
│  │              FULL FINANCIAL REPORT VIEW               │   │
│  │  Balance Sheet | Income Statement | Cash Flow         │   │
│  └──────────────────────────────────────────────────────┘   │
└─────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌─────────────────────────────────────────────────────────────┐
│                     FASTAPI BACKEND                          │
│  /api/ticker/{symbol}     - Lookup company                  │
│  /api/filings/{symbol}    - Get filing list                 │
│  /api/filing/{accession}  - Get parsed filing               │
│  /api/financials/{symbol} - Get parsed financial metrics    │
└─────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌─────────────────────────────────────────────────────────────┐
│                    SEC EDGAR SERVICE                         │
│  - CIK lookup from ticker                                   │
│  - Filing index retrieval                                   │
│  - Document download                                        │
│  - Rate limiting (10 req/sec)                               │
└─────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌─────────────────────────────────────────────────────────────┐
│                   SQLITE/POSTGRESQL DB                       │
│  companies | filings | financial_metrics                    │
└─────────────────────────────────────────────────────────────┘
```

---

## Sprint 1: Foundation (Core Backend + DB)

### Goals
- [ ] Project scaffold with Docker
- [ ] Database schema for companies, filings, metrics
- [ ] SEC EDGAR client with rate limiting
- [ ] Basic API endpoints

### Deliverables

**1.1 Project Structure**
```
sec-analyzer/
├── docker-compose.yml
├── Dockerfile
├── requirements.txt
├── app/
│   ├── __init__.py
│   ├── main.py              # FastAPI app
│   ├── config.py            # Settings
│   ├── database.py          # DB connection
│   ├── models.py            # SQLAlchemy models
│   ├── schemas.py           # Pydantic schemas
│   ├── routers/
│   │   ├── ticker.py
│   │   ├── filings.py
│   │   └── financials.py
│   └── services/
│       ├── edgar.py         # SEC EDGAR client
│       └── parser.py        # Filing parser
├── static/
│   ├── index.html
│   ├── terminal.css
│   └── app.js
└── tests/
    └── test_edgar.py
```

**1.2 Database Schema**
```sql
-- Companies (cached CIK lookups)
CREATE TABLE companies (
    id INTEGER PRIMARY KEY,
    ticker TEXT UNIQUE NOT NULL,
    cik TEXT NOT NULL,
    name TEXT,
    sic_code TEXT,
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
);

-- Filings metadata
CREATE TABLE filings (
    id INTEGER PRIMARY KEY,
    company_id INTEGER REFERENCES companies(id),
    form_type TEXT NOT NULL,           -- 10-K, 10-Q
    filing_date DATE NOT NULL,
    period_end DATE,
    accession_number TEXT UNIQUE NOT NULL,
    document_url TEXT,
    raw_content TEXT,                  -- Original HTML/text
    downloaded_at TIMESTAMP,
    parsed_at TIMESTAMP
);

-- Parsed financial metrics
CREATE TABLE financial_metrics (
    id INTEGER PRIMARY KEY,
    filing_id INTEGER REFERENCES filings(id),
    metric_name TEXT NOT NULL,         -- revenue, net_income, etc.
    metric_value REAL,
    metric_unit TEXT,                  -- USD, shares, percent
    period_type TEXT,                  -- annual, quarterly
    UNIQUE(filing_id, metric_name)
);
```

**1.3 SEC EDGAR Client**
- Ticker → CIK lookup via `company_tickers.json`
- Filing list via submissions API
- Rate limiter: 10 requests/second max
- Proper User-Agent header (SEC requirement)

**1.4 API Endpoints (Sprint 1)**
```
GET  /api/health              - Health check
GET  /api/ticker/{symbol}     - Lookup company info
POST /api/filings/download    - Trigger filing download
```

### Tests
```bash
# Run in container
docker-compose run --rm app pytest tests/ -v
```

---

## Sprint 2: Filing Download & Storage

### Goals
- [ ] Download 10-K and 10-Q filings
- [ ] Store raw content in database
- [ ] Filing list endpoint
- [ ] Background job for downloads

### Deliverables

**2.1 Download Service**
- Fetch filing index for ticker
- Download primary document (10-K/10-Q HTML)
- Extract text content from HTML
- Store in database with metadata

**2.2 API Endpoints**
```
GET  /api/filings/{symbol}              - List filings for ticker
GET  /api/filings/{symbol}/download     - Download latest filings
GET  /api/filing/{accession}            - Get specific filing content
```

**2.3 Background Processing**
- Queue-based download (avoid blocking API)
- Progress tracking per ticker
- Retry logic with exponential backoff

### Tests
- Mock SEC API responses
- Test download flow
- Test duplicate detection

---

## Sprint 3: Financial Data Parsing

### Goals
- [ ] Parse key financial metrics from filings
- [ ] Extract: Revenue, Net Income, EPS, Assets, Liabilities
- [ ] Store structured data in metrics table
- [ ] Financials API endpoint

### Deliverables

**3.1 Parser Service**
Target metrics to extract:
```python
METRICS = [
    # Income Statement
    "total_revenue",
    "cost_of_revenue",
    "gross_profit",
    "operating_income",
    "net_income",
    "eps_basic",
    "eps_diluted",

    # Balance Sheet
    "total_assets",
    "total_liabilities",
    "total_equity",
    "cash_and_equivalents",
    "total_debt",

    # Cash Flow
    "operating_cash_flow",
    "capital_expenditures",
    "free_cash_flow",
]
```

**3.2 Parsing Strategy**
- Use SEC XBRL data when available (structured)
- Fallback to HTML table parsing
- Regex patterns for common formats
- Store with period context (Q1, Q2, Q3, Q4, FY)

**3.3 API Endpoints**
```
GET  /api/financials/{symbol}           - All metrics for ticker
GET  /api/financials/{symbol}/latest    - Most recent filing metrics
GET  /api/financials/{symbol}/history   - Historical trend data
```

### Tests
- Test parsing against real filing samples
- Validate metric extraction accuracy

---

## Sprint 4: Bloomberg-Style Terminal UI

### Goals
- [ ] Dark terminal aesthetic
- [ ] Ticker search with autocomplete
- [ ] Filing list panel
- [ ] Financial metrics display
- [ ] Full report view

### Deliverables

**4.1 Terminal CSS Theme**
```css
/* Bloomberg-inspired palette */
:root {
    --bg-primary: #0a0a0a;
    --bg-secondary: #1a1a1a;
    --bg-panel: #0d1117;
    --text-primary: #ff6600;      /* Bloomberg orange */
    --text-secondary: #00ff00;    /* Green for positive */
    --text-tertiary: #ffffff;
    --text-negative: #ff4444;     /* Red for negative */
    --border: #333333;
    --font-mono: 'IBM Plex Mono', 'Consolas', monospace;
}
```

**4.2 UI Components**
- Header bar with logo + clock
- Ticker input with keyboard navigation
- Split-panel layout (filing list | metrics)
- Data tables with sorting
- Full-screen report view
- Loading states (terminal-style spinners)

**4.3 Interactions**
- Type ticker → auto-fetch company
- Click filing → show details
- Keyboard shortcuts (like Bloomberg)
  - `/` to focus search
  - `ESC` to clear
  - Arrow keys to navigate

**4.4 Pages**
```
/                       - Main terminal view
/report/{accession}     - Full filing report
```

### Tests
- Manual UI testing
- API integration smoke tests

---

## Sprint 5: Cloud Deployment & Polish

### Goals
- [ ] Production Dockerfile
- [ ] CI/CD pipeline
- [ ] Health monitoring
- [ ] Error handling & logging
- [ ] Documentation

### Deliverables

**5.1 Docker Production Build**
```dockerfile
FROM python:3.11-slim
# Multi-stage build for smaller image
# Non-root user for security
# Health check endpoint
```

**5.2 docker-compose.yml**
```yaml
services:
  app:
    build: .
    ports:
      - "8000:8000"
    environment:
      - DATABASE_URL=sqlite:///./data/sec.db
    volumes:
      - ./data:/app/data
    healthcheck:
      test: ["CMD", "curl", "-f", "http://localhost:8000/api/health"]
```

**5.3 CI/CD (GitHub Actions)**
```yaml
# .github/workflows/ci.yml
- Run tests
- Build Docker image
- Push to registry (optional)
```

**5.4 Logging & Monitoring**
- Structured JSON logging
- Request timing
- Error tracking
- SEC API rate limit monitoring

---

## Quick Start (After Implementation)

```bash
# Clone and run
git clone <repo>
cd sec-analyzer

# Start with Docker
docker-compose up --build

# Open terminal UI
open http://localhost:8000

# Or use API directly
curl http://localhost:8000/api/ticker/AAPL
curl http://localhost:8000/api/filings/AAPL
curl http://localhost:8000/api/financials/AAPL
```

---

## File Inventory

| File | Purpose | Sprint |
|------|---------|--------|
| `Dockerfile` | Container build | 1 |
| `docker-compose.yml` | Local dev orchestration | 1 |
| `requirements.txt` | Python dependencies | 1 |
| `app/main.py` | FastAPI application | 1 |
| `app/database.py` | DB connection + models | 1 |
| `app/services/edgar.py` | SEC EDGAR client | 1-2 |
| `app/services/parser.py` | Financial data parser | 3 |
| `app/routers/*.py` | API route handlers | 1-3 |
| `static/index.html` | Terminal UI | 4 |
| `static/terminal.css` | Bloomberg styling | 4 |
| `static/app.js` | UI interactions | 4 |
| `tests/*.py` | Test suite | All |

---

## Success Criteria

1. **Query any S&P 500 ticker** → Get company info
2. **Download 10-K/10-Q filings** → Stored in DB
3. **Parse financial metrics** → Structured data available
4. **Terminal UI** → Bloomberg-style display
5. **Cloud-native** → `docker-compose up` and it works
6. **Tests pass** → `pytest` green

---

## Out of Scope (Future)

- Real-time stock prices
- 8-K filings
- Multi-user auth
- Alerts/notifications
- PDF filing support
- Mobile responsive design
