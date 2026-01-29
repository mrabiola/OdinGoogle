//! SEC Filing Downloader - High-performance Rust implementation
//!
//! Downloads 10-K and 10-Q filings from SEC EDGAR with concurrent requests,
//! automatic rate limiting, and SQLite storage.

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use clap::{Parser, Subcommand};
use futures::stream::{self, StreamExt};
use governor::{Quota, RateLimiter};
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use reqwest::Client;
use rusqlite::{params, Connection};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tracing::{debug, error, info, warn};

/// SEC EDGAR base URLs
const SEC_EDGAR_SEARCH_API: &str = "https://efts.sec.gov/LATEST/search-index";
const SEC_EDGAR_SUBMISSIONS: &str = "https://data.sec.gov/submissions";
const SEC_EDGAR_ARCHIVES: &str = "https://www.sec.gov/Archives/edgar/data";

/// Default user agent - UPDATE WITH YOUR EMAIL
const USER_AGENT: &str = "SEC Filing Downloader/1.0 (contact@example.com)";

/// Rate limit: 10 requests per second (SEC guideline)
const RATE_LIMIT_PER_SECOND: u32 = 10;

/// Maximum concurrent downloads
const MAX_CONCURRENT_DOWNLOADS: usize = 5;

#[derive(Parser)]
#[command(name = "sec-downloader")]
#[command(about = "Download SEC 10-K and 10-Q filings to SQLite database")]
#[command(version)]
struct Cli {
    /// Path to SQLite database file
    #[arg(short, long, default_value = "sec_filings.db")]
    database: PathBuf,

    /// Your email for SEC User-Agent header (required by SEC)
    #[arg(short, long, env = "SEC_USER_EMAIL")]
    email: Option<String>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Download filings for one or more tickers
    Download {
        /// Ticker symbols (comma-separated or multiple args)
        #[arg(required = true)]
        tickers: Vec<String>,

        /// Form types to download
        #[arg(short, long, default_values = ["10-K", "10-Q"])]
        forms: Vec<String>,

        /// Maximum number of filings per ticker
        #[arg(short, long, default_value = "10")]
        count: usize,
    },

    /// Query downloaded filings
    Query {
        /// Filter by ticker
        #[arg(short, long)]
        ticker: Option<String>,

        /// Filter by form type (10-K or 10-Q)
        #[arg(short, long)]
        form: Option<String>,

        /// Maximum results to return
        #[arg(short, long, default_value = "20")]
        limit: usize,

        /// Output format (table, json, csv)
        #[arg(short, long, default_value = "table")]
        output: String,
    },

    /// Get full content of a specific filing
    Content {
        /// Accession number of the filing
        accession_number: String,

        /// Output format (html, text, both)
        #[arg(short, long, default_value = "text")]
        format: String,

        /// Save to file instead of stdout
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Show database statistics
    Stats,

    /// Export filings to files
    Export {
        /// Output directory
        #[arg(short, long, default_value = "exports")]
        output_dir: PathBuf,

        /// Filter by ticker
        #[arg(short, long)]
        ticker: Option<String>,

        /// Export format (html, text, both)
        #[arg(short, long, default_value = "text")]
        format: String,
    },
}

/// SEC filing metadata from EDGAR API
#[derive(Debug, Clone, Serialize, Deserialize)]
struct FilingMetadata {
    ticker: String,
    cik: String,
    form_type: String,
    filing_date: String,
    period_end: Option<String>,
    accession_number: String,
    document_url: String,
}

/// Filing record stored in database
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Filing {
    id: Option<i64>,
    ticker: String,
    cik: String,
    form_type: String,
    filing_date: String,
    period_end: Option<String>,
    accession_number: String,
    document_url: String,
    html_content: Option<String>,
    text_content: Option<String>,
    downloaded_at: String,
    file_size: Option<i64>,
}

/// SEC EDGAR company submission response
#[derive(Debug, Deserialize)]
struct CompanySubmissions {
    cik: String,
    #[serde(default)]
    tickers: Vec<String>,
    filings: FilingsData,
}

#[derive(Debug, Deserialize)]
struct FilingsData {
    recent: RecentFilings,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecentFilings {
    accession_number: Vec<String>,
    filing_date: Vec<String>,
    report_date: Vec<String>,
    form: Vec<String>,
    primary_document: Vec<String>,
}

/// SEC Filing Downloader
struct SECFilingDownloader {
    client: Client,
    db: Arc<Mutex<Connection>>,
    rate_limiter: Arc<RateLimiter<governor::state::NotKeyed, governor::state::InMemoryState, governor::clock::DefaultClock>>,
    user_agent: String,
}

impl SECFilingDownloader {
    /// Create a new downloader instance
    async fn new(db_path: &PathBuf, email: Option<&str>) -> Result<Self> {
        // Build user agent with email if provided
        let user_agent = match email {
            Some(e) => format!("SEC Filing Downloader/1.0 ({})", e),
            None => USER_AGENT.to_string(),
        };

        // Create HTTP client
        let client = Client::builder()
            .user_agent(&user_agent)
            .timeout(Duration::from_secs(60))
            .gzip(true)
            .build()
            .context("Failed to create HTTP client")?;

        // Open/create database
        let conn = Connection::open(db_path)
            .context("Failed to open database")?;

        // Initialize schema
        Self::init_database(&conn)?;

        // Create rate limiter (10 requests per second)
        let rate_limiter = RateLimiter::direct(Quota::per_second(
            NonZeroU32::new(RATE_LIMIT_PER_SECOND).unwrap(),
        ));

        Ok(Self {
            client,
            db: Arc::new(Mutex::new(conn)),
            rate_limiter: Arc::new(rate_limiter),
            user_agent,
        })
    }

    /// Initialize database schema
    fn init_database(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS filings (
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

            CREATE INDEX IF NOT EXISTS idx_ticker_form ON filings(ticker, form_type);
            CREATE INDEX IF NOT EXISTS idx_filing_date ON filings(filing_date DESC);
            CREATE INDEX IF NOT EXISTS idx_accession ON filings(accession_number);
            "#,
        )
        .context("Failed to initialize database schema")?;

        Ok(())
    }

    /// Look up CIK from ticker symbol
    async fn get_cik(&self, ticker: &str) -> Result<String> {
        self.rate_limiter.until_ready().await;

        let url = format!(
            "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK={}&type=&dateb=&owner=include&count=1&output=atom",
            ticker.to_uppercase()
        );

        let response = self.client.get(&url).send().await?;
        let text = response.text().await?;

        // Parse CIK from response - look for CIK pattern
        if let Some(start) = text.find("CIK=") {
            let rest = &text[start + 4..];
            if let Some(end) = rest.find('&').or_else(|| rest.find('"')) {
                let cik = rest[..end].trim_start_matches('0');
                return Ok(cik.to_string());
            }
        }

        // Alternative: try the ticker-to-CIK JSON mapping
        self.rate_limiter.until_ready().await;
        let json_url = "https://www.sec.gov/files/company_tickers.json";
        let response = self.client.get(json_url).send().await?;
        let data: serde_json::Value = response.json().await?;

        if let Some(obj) = data.as_object() {
            for (_, company) in obj {
                if let Some(t) = company.get("ticker").and_then(|v| v.as_str()) {
                    if t.eq_ignore_ascii_case(ticker) {
                        if let Some(cik) = company.get("cik_str").and_then(|v| v.as_u64()) {
                            return Ok(cik.to_string());
                        }
                    }
                }
            }
        }

        anyhow::bail!("Could not find CIK for ticker: {}", ticker)
    }

    /// Fetch filing metadata for a company
    async fn fetch_filing_metadata(
        &self,
        ticker: &str,
        cik: &str,
        form_types: &[String],
        count: usize,
    ) -> Result<Vec<FilingMetadata>> {
        self.rate_limiter.until_ready().await;

        // Pad CIK to 10 digits
        let cik_padded = format!("{:0>10}", cik);
        let url = format!("{}/CIK{}.json", SEC_EDGAR_SUBMISSIONS, cik_padded);

        debug!("Fetching submissions from: {}", url);

        let response = self.client.get(&url).send().await?;

        if !response.status().is_success() {
            anyhow::bail!("Failed to fetch submissions: HTTP {}", response.status());
        }

        let submissions: CompanySubmissions = response.json().await?;
        let recent = &submissions.filings.recent;

        let mut filings = Vec::new();

        for i in 0..recent.form.len() {
            let form = &recent.form[i];

            // Check if this form type is requested
            if !form_types.iter().any(|ft| ft.eq_ignore_ascii_case(form)) {
                continue;
            }

            // Parse accession number for URL construction
            let accession = &recent.accession_number[i];
            let accession_no_dashes = accession.replace('-', "");
            let primary_doc = &recent.primary_document[i];

            let document_url = format!(
                "{}/{}/{}/{}",
                SEC_EDGAR_ARCHIVES, cik, accession_no_dashes, primary_doc
            );

            let period_end = if recent.report_date[i].is_empty() {
                None
            } else {
                Some(recent.report_date[i].clone())
            };

            filings.push(FilingMetadata {
                ticker: ticker.to_uppercase(),
                cik: cik.to_string(),
                form_type: form.clone(),
                filing_date: recent.filing_date[i].clone(),
                period_end,
                accession_number: accession.clone(),
                document_url,
            });

            if filings.len() >= count {
                break;
            }
        }

        Ok(filings)
    }

    /// Check if filing already exists in database
    async fn filing_exists(&self, accession_number: &str) -> Result<bool> {
        let db = self.db.lock().await;
        let count: i64 = db.query_row(
            "SELECT COUNT(*) FROM filings WHERE accession_number = ?",
            params![accession_number],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// Download and store a single filing
    async fn download_filing(&self, metadata: &FilingMetadata) -> Result<()> {
        // Check if already downloaded
        if self.filing_exists(&metadata.accession_number).await? {
            debug!("Filing {} already exists, skipping", metadata.accession_number);
            return Ok(());
        }

        self.rate_limiter.until_ready().await;

        debug!("Downloading: {}", metadata.document_url);

        let response = self.client.get(&metadata.document_url).send().await?;

        if !response.status().is_success() {
            anyhow::bail!("Failed to download filing: HTTP {}", response.status());
        }

        let html_content = response.text().await?;
        let file_size = html_content.len() as i64;

        // Extract text content from HTML
        let text_content = Self::extract_text(&html_content);

        let downloaded_at = Utc::now().to_rfc3339();

        // Store in database
        let db = self.db.lock().await;
        db.execute(
            r#"
            INSERT INTO filings (
                ticker, cik, form_type, filing_date, period_end,
                accession_number, document_url, html_content, text_content,
                downloaded_at, file_size
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            "#,
            params![
                metadata.ticker,
                metadata.cik,
                metadata.form_type,
                metadata.filing_date,
                metadata.period_end,
                metadata.accession_number,
                metadata.document_url,
                html_content,
                text_content,
                downloaded_at,
                file_size,
            ],
        )
        .context("Failed to insert filing into database")?;

        Ok(())
    }

    /// Extract plain text from HTML content
    fn extract_text(html: &str) -> String {
        // Use html2text for conversion
        html2text::from_read(html.as_bytes(), 120)
    }

    /// Download filings for a ticker
    async fn download_ticker_filings(
        &self,
        ticker: &str,
        form_types: &[String],
        count: usize,
        progress: Option<&ProgressBar>,
    ) -> Result<usize> {
        info!("Looking up CIK for ticker: {}", ticker);

        let cik = self.get_cik(ticker).await?;
        info!("Found CIK {} for {}", cik, ticker);

        let filings = self.fetch_filing_metadata(ticker, &cik, form_types, count).await?;
        info!("Found {} filings to download", filings.len());

        let total = filings.len();
        let mut downloaded = 0;

        for (i, filing) in filings.iter().enumerate() {
            if let Some(pb) = progress {
                pb.set_message(format!(
                    "{} {} ({}/{})",
                    filing.ticker, filing.form_type, i + 1, total
                ));
            }

            match self.download_filing(filing).await {
                Ok(()) => {
                    downloaded += 1;
                    debug!("Downloaded: {} {}", filing.ticker, filing.accession_number);
                }
                Err(e) => {
                    warn!("Failed to download {}: {}", filing.accession_number, e);
                }
            }

            if let Some(pb) = progress {
                pb.inc(1);
            }
        }

        Ok(downloaded)
    }

    /// Query filings from database
    async fn query_filings(
        &self,
        ticker: Option<&str>,
        form_type: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Filing>> {
        let db = self.db.lock().await;

        let mut sql = String::from(
            "SELECT id, ticker, cik, form_type, filing_date, period_end, \
             accession_number, document_url, NULL as html_content, NULL as text_content, \
             downloaded_at, file_size FROM filings WHERE 1=1",
        );

        let mut params_vec: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if let Some(t) = ticker {
            sql.push_str(" AND ticker = ?");
            params_vec.push(Box::new(t.to_uppercase()));
        }

        if let Some(f) = form_type {
            sql.push_str(" AND form_type = ?");
            params_vec.push(Box::new(f.to_uppercase()));
        }

        sql.push_str(" ORDER BY filing_date DESC LIMIT ?");
        params_vec.push(Box::new(limit as i64));

        let params_refs: Vec<&dyn rusqlite::ToSql> = params_vec.iter().map(|p| p.as_ref()).collect();

        let mut stmt = db.prepare(&sql)?;
        let filings = stmt
            .query_map(params_refs.as_slice(), |row| {
                Ok(Filing {
                    id: row.get(0)?,
                    ticker: row.get(1)?,
                    cik: row.get(2)?,
                    form_type: row.get(3)?,
                    filing_date: row.get(4)?,
                    period_end: row.get(5)?,
                    accession_number: row.get(6)?,
                    document_url: row.get(7)?,
                    html_content: row.get(8)?,
                    text_content: row.get(9)?,
                    downloaded_at: row.get(10)?,
                    file_size: row.get(11)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(filings)
    }

    /// Get full content of a filing
    async fn get_filing_content(&self, accession_number: &str) -> Result<Option<Filing>> {
        let db = self.db.lock().await;

        let result = db.query_row(
            "SELECT id, ticker, cik, form_type, filing_date, period_end, \
             accession_number, document_url, html_content, text_content, \
             downloaded_at, file_size FROM filings WHERE accession_number = ?",
            params![accession_number],
            |row| {
                Ok(Filing {
                    id: row.get(0)?,
                    ticker: row.get(1)?,
                    cik: row.get(2)?,
                    form_type: row.get(3)?,
                    filing_date: row.get(4)?,
                    period_end: row.get(5)?,
                    accession_number: row.get(6)?,
                    document_url: row.get(7)?,
                    html_content: row.get(8)?,
                    text_content: row.get(9)?,
                    downloaded_at: row.get(10)?,
                    file_size: row.get(11)?,
                })
            },
        );

        match result {
            Ok(filing) => Ok(Some(filing)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Get database statistics
    async fn get_stats(&self) -> Result<serde_json::Value> {
        let db = self.db.lock().await;

        let total_filings: i64 =
            db.query_row("SELECT COUNT(*) FROM filings", [], |row| row.get(0))?;

        let total_size: i64 = db.query_row(
            "SELECT COALESCE(SUM(file_size), 0) FROM filings",
            [],
            |row| row.get(0),
        )?;

        let ticker_count: i64 = db.query_row(
            "SELECT COUNT(DISTINCT ticker) FROM filings",
            [],
            |row| row.get(0),
        )?;

        let mut stmt = db.prepare(
            "SELECT form_type, COUNT(*) FROM filings GROUP BY form_type ORDER BY COUNT(*) DESC",
        )?;
        let form_counts: Vec<(String, i64)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;

        let mut stmt = db.prepare(
            "SELECT ticker, COUNT(*) FROM filings GROUP BY ticker ORDER BY COUNT(*) DESC LIMIT 10",
        )?;
        let ticker_filing_counts: Vec<(String, i64)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(serde_json::json!({
            "total_filings": total_filings,
            "total_size_bytes": total_size,
            "total_size_mb": total_size as f64 / 1_000_000.0,
            "unique_tickers": ticker_count,
            "filings_by_form": form_counts.into_iter().collect::<std::collections::HashMap<_, _>>(),
            "top_tickers": ticker_filing_counts.into_iter().collect::<std::collections::HashMap<_, _>>(),
        }))
    }
}

/// Print filings as a table
fn print_filings_table(filings: &[Filing]) {
    if filings.is_empty() {
        println!("No filings found.");
        return;
    }

    println!(
        "{:<8} {:<8} {:<12} {:<12} {:<24} {:>10}",
        "Ticker", "Form", "Filed", "Period", "Accession", "Size"
    );
    println!("{}", "-".repeat(80));

    for filing in filings {
        let size = filing
            .file_size
            .map(|s| format!("{:.1}KB", s as f64 / 1024.0))
            .unwrap_or_else(|| "-".to_string());

        let period = filing.period_end.as_deref().unwrap_or("-");

        println!(
            "{:<8} {:<8} {:<12} {:<12} {:<24} {:>10}",
            filing.ticker, filing.form_type, filing.filing_date, period, filing.accession_number, size
        );
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("sec_filing_downloader=info".parse().unwrap()),
        )
        .init();

    let cli = Cli::parse();

    let downloader = SECFilingDownloader::new(&cli.database, cli.email.as_deref()).await?;

    match cli.command {
        Commands::Download {
            tickers,
            forms,
            count,
        } => {
            // Flatten tickers (handle comma-separated input)
            let tickers: Vec<String> = tickers
                .iter()
                .flat_map(|t| t.split(',').map(|s| s.trim().to_uppercase()))
                .filter(|s| !s.is_empty())
                .collect();

            info!("Downloading filings for {} tickers", tickers.len());

            let multi_progress = MultiProgress::new();
            let style = ProgressStyle::default_bar()
                .template("{spinner:.green} [{bar:40.cyan/blue}] {pos}/{len} {msg}")
                .unwrap()
                .progress_chars("#>-");

            let mut total_downloaded = 0;

            for ticker in &tickers {
                let pb = multi_progress.add(ProgressBar::new(count as u64));
                pb.set_style(style.clone());
                pb.set_message(format!("Starting {}", ticker));

                match downloader
                    .download_ticker_filings(ticker, &forms, count, Some(&pb))
                    .await
                {
                    Ok(n) => {
                        pb.finish_with_message(format!("{}: {} filings downloaded", ticker, n));
                        total_downloaded += n;
                    }
                    Err(e) => {
                        pb.finish_with_message(format!("{}: Error - {}", ticker, e));
                        error!("Failed to download filings for {}: {}", ticker, e);
                    }
                }
            }

            println!("\nTotal: {} filings downloaded", total_downloaded);
        }

        Commands::Query {
            ticker,
            form,
            limit,
            output,
        } => {
            let filings = downloader
                .query_filings(ticker.as_deref(), form.as_deref(), limit)
                .await?;

            match output.as_str() {
                "json" => {
                    println!("{}", serde_json::to_string_pretty(&filings)?);
                }
                "csv" => {
                    println!("ticker,form_type,filing_date,period_end,accession_number,file_size");
                    for f in &filings {
                        println!(
                            "{},{},{},{},{},{}",
                            f.ticker,
                            f.form_type,
                            f.filing_date,
                            f.period_end.as_deref().unwrap_or(""),
                            f.accession_number,
                            f.file_size.unwrap_or(0)
                        );
                    }
                }
                _ => {
                    print_filings_table(&filings);
                }
            }
        }

        Commands::Content {
            accession_number,
            format,
            output,
        } => {
            match downloader.get_filing_content(&accession_number).await? {
                Some(filing) => {
                    let content = match format.as_str() {
                        "html" => filing.html_content.unwrap_or_default(),
                        "text" => filing.text_content.unwrap_or_default(),
                        "both" => {
                            format!(
                                "=== HTML ===\n{}\n\n=== TEXT ===\n{}",
                                filing.html_content.unwrap_or_default(),
                                filing.text_content.unwrap_or_default()
                            )
                        }
                        _ => filing.text_content.unwrap_or_default(),
                    };

                    if let Some(path) = output {
                        std::fs::write(&path, &content)?;
                        println!("Content saved to: {}", path.display());
                    } else {
                        println!("{}", content);
                    }
                }
                None => {
                    println!("Filing not found: {}", accession_number);
                }
            }
        }

        Commands::Stats => {
            let stats = downloader.get_stats().await?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }

        Commands::Export {
            output_dir,
            ticker,
            format,
        } => {
            std::fs::create_dir_all(&output_dir)?;

            let filings = downloader
                .query_filings(ticker.as_deref(), None, 1000)
                .await?;

            println!("Exporting {} filings to {}", filings.len(), output_dir.display());

            for filing in &filings {
                let content = downloader.get_filing_content(&filing.accession_number).await?;
                if let Some(f) = content {
                    let base_name = format!(
                        "{}_{}_{}",
                        f.ticker,
                        f.form_type.replace('-', ""),
                        f.filing_date
                    );

                    match format.as_str() {
                        "html" | "both" => {
                            let path = output_dir.join(format!("{}.html", base_name));
                            if let Some(html) = &f.html_content {
                                std::fs::write(&path, html)?;
                            }
                        }
                        _ => {}
                    }

                    match format.as_str() {
                        "text" | "both" => {
                            let path = output_dir.join(format!("{}.txt", base_name));
                            if let Some(text) = &f.text_content {
                                std::fs::write(&path, text)?;
                            }
                        }
                        _ => {}
                    }
                }
            }

            println!("Export complete!");
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn test_database_initialization() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("test.db");

        let downloader = SECFilingDownloader::new(&db_path, None).await.unwrap();

        // Check that tables exist
        let db = downloader.db.lock().await;
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='filings'",
                [],
                |row| row.get(0),
            )
            .unwrap();

        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn test_text_extraction() {
        let html = r#"
            <html>
            <body>
                <h1>Test Document</h1>
                <p>This is a paragraph with <strong>bold</strong> text.</p>
                <table>
                    <tr><td>Cell 1</td><td>Cell 2</td></tr>
                </table>
            </body>
            </html>
        "#;

        let text = SECFilingDownloader::extract_text(html);
        assert!(text.contains("Test Document"));
        assert!(text.contains("paragraph"));
    }
}
