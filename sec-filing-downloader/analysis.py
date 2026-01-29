#!/usr/bin/env python3
"""
SEC Filing Analysis Script

This Python script provides data analysis capabilities for the SEC filings
downloaded by the Rust downloader. It uses pandas for analysis and can
query the same SQLite database.

Usage:
    python analysis.py --help
    python analysis.py summary
    python analysis.py search --keyword "revenue growth"
    python analysis.py compare AAPL MSFT GOOGL
    python analysis.py export --ticker AAPL --format csv
"""

import argparse
import sqlite3
import sys
from datetime import datetime
from pathlib import Path
from typing import Optional

try:
    import pandas as pd
    PANDAS_AVAILABLE = True
except ImportError:
    PANDAS_AVAILABLE = False
    print("Warning: pandas not installed. Some features will be limited.")
    print("Install with: pip install pandas")


class SECFilingAnalyzer:
    """Analyze SEC filings stored in SQLite database."""

    def __init__(self, db_path: str = "sec_filings.db"):
        """Initialize analyzer with database path."""
        self.db_path = db_path
        self.conn = sqlite3.connect(db_path)
        self.conn.row_factory = sqlite3.Row

    def close(self):
        """Close database connection."""
        self.conn.close()

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc_val, exc_tb):
        self.close()

    def get_summary(self) -> dict:
        """Get summary statistics of the database."""
        cursor = self.conn.cursor()

        # Total filings
        cursor.execute("SELECT COUNT(*) FROM filings")
        total_filings = cursor.fetchone()[0]

        # Total size
        cursor.execute("SELECT COALESCE(SUM(file_size), 0) FROM filings")
        total_size = cursor.fetchone()[0]

        # Unique tickers
        cursor.execute("SELECT COUNT(DISTINCT ticker) FROM filings")
        unique_tickers = cursor.fetchone()[0]

        # Filings by form type
        cursor.execute("""
            SELECT form_type, COUNT(*) as count
            FROM filings
            GROUP BY form_type
            ORDER BY count DESC
        """)
        by_form = dict(cursor.fetchall())

        # Date range
        cursor.execute("""
            SELECT MIN(filing_date), MAX(filing_date)
            FROM filings
        """)
        date_range = cursor.fetchone()

        # Top tickers
        cursor.execute("""
            SELECT ticker, COUNT(*) as count
            FROM filings
            GROUP BY ticker
            ORDER BY count DESC
            LIMIT 10
        """)
        top_tickers = dict(cursor.fetchall())

        return {
            "total_filings": total_filings,
            "total_size_mb": round(total_size / 1_000_000, 2),
            "unique_tickers": unique_tickers,
            "filings_by_form": by_form,
            "date_range": {
                "earliest": date_range[0],
                "latest": date_range[1]
            },
            "top_tickers": top_tickers
        }

    def search_filings(
        self,
        keyword: str,
        ticker: Optional[str] = None,
        form_type: Optional[str] = None,
        limit: int = 50
    ) -> list:
        """Search filings for a keyword in text content."""
        cursor = self.conn.cursor()

        query = """
            SELECT ticker, form_type, filing_date, accession_number,
                   SUBSTR(text_content, MAX(1, INSTR(LOWER(text_content), LOWER(?)) - 100), 300) as context
            FROM filings
            WHERE LOWER(text_content) LIKE ?
        """
        params = [keyword, f"%{keyword.lower()}%"]

        if ticker:
            query += " AND ticker = ?"
            params.append(ticker.upper())

        if form_type:
            query += " AND form_type = ?"
            params.append(form_type.upper())

        query += " ORDER BY filing_date DESC LIMIT ?"
        params.append(limit)

        cursor.execute(query, params)

        results = []
        for row in cursor.fetchall():
            results.append({
                "ticker": row["ticker"],
                "form_type": row["form_type"],
                "filing_date": row["filing_date"],
                "accession_number": row["accession_number"],
                "context": "..." + row["context"].replace("\n", " ").strip() + "..."
            })

        return results

    def compare_tickers(self, tickers: list) -> dict:
        """Compare filing statistics across multiple tickers."""
        cursor = self.conn.cursor()

        results = {}
        for ticker in tickers:
            ticker = ticker.upper()
            cursor.execute("""
                SELECT
                    COUNT(*) as total_filings,
                    SUM(CASE WHEN form_type = '10-K' THEN 1 ELSE 0 END) as annual_reports,
                    SUM(CASE WHEN form_type = '10-Q' THEN 1 ELSE 0 END) as quarterly_reports,
                    MIN(filing_date) as earliest_filing,
                    MAX(filing_date) as latest_filing,
                    AVG(file_size) as avg_file_size
                FROM filings
                WHERE ticker = ?
            """, [ticker])

            row = cursor.fetchone()
            if row and row["total_filings"] > 0:
                results[ticker] = {
                    "total_filings": row["total_filings"],
                    "10-K_count": row["annual_reports"],
                    "10-Q_count": row["quarterly_reports"],
                    "earliest_filing": row["earliest_filing"],
                    "latest_filing": row["latest_filing"],
                    "avg_file_size_kb": round(row["avg_file_size"] / 1024, 2) if row["avg_file_size"] else 0
                }
            else:
                results[ticker] = {"error": "No filings found"}

        return results

    def get_filings_df(
        self,
        ticker: Optional[str] = None,
        form_type: Optional[str] = None,
        include_content: bool = False
    ) -> "pd.DataFrame":
        """Get filings as a pandas DataFrame."""
        if not PANDAS_AVAILABLE:
            raise ImportError("pandas is required for this feature")

        if include_content:
            columns = "*"
        else:
            columns = "id, ticker, cik, form_type, filing_date, period_end, accession_number, document_url, downloaded_at, file_size"

        query = f"SELECT {columns} FROM filings WHERE 1=1"
        params = []

        if ticker:
            query += " AND ticker = ?"
            params.append(ticker.upper())

        if form_type:
            query += " AND form_type = ?"
            params.append(form_type.upper())

        query += " ORDER BY filing_date DESC"

        return pd.read_sql_query(query, self.conn, params=params)

    def export_to_csv(
        self,
        output_path: str,
        ticker: Optional[str] = None,
        form_type: Optional[str] = None
    ):
        """Export filings metadata to CSV."""
        if not PANDAS_AVAILABLE:
            raise ImportError("pandas is required for CSV export")

        df = self.get_filings_df(ticker=ticker, form_type=form_type)
        df.to_csv(output_path, index=False)
        print(f"Exported {len(df)} filings to {output_path}")

    def analyze_filing_sizes(self, ticker: Optional[str] = None) -> dict:
        """Analyze filing sizes and trends."""
        if not PANDAS_AVAILABLE:
            raise ImportError("pandas is required for this feature")

        df = self.get_filings_df(ticker=ticker)

        if df.empty:
            return {"error": "No filings found"}

        df["file_size_kb"] = df["file_size"] / 1024
        df["filing_date"] = pd.to_datetime(df["filing_date"])
        df["year"] = df["filing_date"].dt.year

        # Overall stats
        stats = {
            "total_filings": len(df),
            "avg_size_kb": round(df["file_size_kb"].mean(), 2),
            "min_size_kb": round(df["file_size_kb"].min(), 2),
            "max_size_kb": round(df["file_size_kb"].max(), 2),
            "std_size_kb": round(df["file_size_kb"].std(), 2),
        }

        # By form type
        by_form = df.groupby("form_type")["file_size_kb"].agg(["mean", "count"]).round(2)
        stats["by_form_type"] = by_form.to_dict()

        # By year (if enough data)
        if df["year"].nunique() > 1:
            by_year = df.groupby("year")["file_size_kb"].mean().round(2)
            stats["avg_size_by_year"] = by_year.to_dict()

        return stats

    def find_recent_filings(self, days: int = 30, form_type: Optional[str] = None) -> list:
        """Find filings from the last N days."""
        cursor = self.conn.cursor()

        query = """
            SELECT ticker, form_type, filing_date, accession_number, file_size
            FROM filings
            WHERE filing_date >= date('now', ?)
        """
        params = [f"-{days} days"]

        if form_type:
            query += " AND form_type = ?"
            params.append(form_type.upper())

        query += " ORDER BY filing_date DESC"

        cursor.execute(query, params)

        results = []
        for row in cursor.fetchall():
            results.append({
                "ticker": row["ticker"],
                "form_type": row["form_type"],
                "filing_date": row["filing_date"],
                "accession_number": row["accession_number"],
                "file_size_kb": round(row["file_size"] / 1024, 2) if row["file_size"] else 0
            })

        return results

    def extract_section_mentions(
        self,
        keyword: str,
        ticker: Optional[str] = None,
        count_only: bool = True
    ) -> dict:
        """Count or extract mentions of a keyword across filings."""
        cursor = self.conn.cursor()

        query = """
            SELECT ticker, form_type, filing_date, accession_number, text_content
            FROM filings
            WHERE 1=1
        """
        params = []

        if ticker:
            query += " AND ticker = ?"
            params.append(ticker.upper())

        cursor.execute(query, params)

        results = {}
        for row in cursor.fetchall():
            text = row["text_content"] or ""
            count = text.lower().count(keyword.lower())

            if count > 0:
                key = f"{row['ticker']}_{row['form_type']}_{row['filing_date']}"
                if count_only:
                    results[key] = count
                else:
                    results[key] = {
                        "count": count,
                        "accession_number": row["accession_number"]
                    }

        return dict(sorted(results.items(), key=lambda x: x[1] if count_only else x[1]["count"], reverse=True))


def print_summary(summary: dict):
    """Pretty print summary statistics."""
    print("\n" + "=" * 60)
    print("SEC FILINGS DATABASE SUMMARY")
    print("=" * 60)

    print(f"\nTotal Filings: {summary['total_filings']}")
    print(f"Total Size: {summary['total_size_mb']} MB")
    print(f"Unique Tickers: {summary['unique_tickers']}")

    if summary['date_range']['earliest']:
        print(f"\nDate Range: {summary['date_range']['earliest']} to {summary['date_range']['latest']}")

    print("\nFilings by Form Type:")
    for form, count in summary['filings_by_form'].items():
        print(f"  {form}: {count}")

    print("\nTop 10 Tickers by Filing Count:")
    for ticker, count in summary['top_tickers'].items():
        print(f"  {ticker}: {count}")

    print("=" * 60 + "\n")


def main():
    parser = argparse.ArgumentParser(
        description="Analyze SEC filings from SQLite database"
    )
    parser.add_argument(
        "--db",
        default="sec_filings.db",
        help="Path to SQLite database (default: sec_filings.db)"
    )

    subparsers = parser.add_subparsers(dest="command", help="Commands")

    # Summary command
    subparsers.add_parser("summary", help="Show database summary statistics")

    # Search command
    search_parser = subparsers.add_parser("search", help="Search filings for keywords")
    search_parser.add_argument("--keyword", "-k", required=True, help="Keyword to search for")
    search_parser.add_argument("--ticker", "-t", help="Filter by ticker")
    search_parser.add_argument("--form", "-f", help="Filter by form type (10-K, 10-Q)")
    search_parser.add_argument("--limit", "-l", type=int, default=20, help="Max results")

    # Compare command
    compare_parser = subparsers.add_parser("compare", help="Compare multiple tickers")
    compare_parser.add_argument("tickers", nargs="+", help="Tickers to compare")

    # Export command
    export_parser = subparsers.add_parser("export", help="Export filings to CSV")
    export_parser.add_argument("--output", "-o", default="filings_export.csv", help="Output file")
    export_parser.add_argument("--ticker", "-t", help="Filter by ticker")
    export_parser.add_argument("--form", "-f", help="Filter by form type")

    # Recent command
    recent_parser = subparsers.add_parser("recent", help="Find recent filings")
    recent_parser.add_argument("--days", "-d", type=int, default=30, help="Days to look back")
    recent_parser.add_argument("--form", "-f", help="Filter by form type")

    # Sizes command
    sizes_parser = subparsers.add_parser("sizes", help="Analyze filing sizes")
    sizes_parser.add_argument("--ticker", "-t", help="Filter by ticker")

    # Mentions command
    mentions_parser = subparsers.add_parser("mentions", help="Count keyword mentions")
    mentions_parser.add_argument("--keyword", "-k", required=True, help="Keyword to count")
    mentions_parser.add_argument("--ticker", "-t", help="Filter by ticker")

    args = parser.parse_args()

    if not args.command:
        parser.print_help()
        return

    # Check if database exists
    if not Path(args.db).exists():
        print(f"Error: Database not found at {args.db}")
        print("Run the Rust downloader first to create and populate the database.")
        sys.exit(1)

    with SECFilingAnalyzer(args.db) as analyzer:
        if args.command == "summary":
            summary = analyzer.get_summary()
            print_summary(summary)

        elif args.command == "search":
            results = analyzer.search_filings(
                keyword=args.keyword,
                ticker=args.ticker,
                form_type=args.form,
                limit=args.limit
            )
            print(f"\nFound {len(results)} filings containing '{args.keyword}':\n")
            for r in results:
                print(f"{r['ticker']} {r['form_type']} ({r['filing_date']})")
                print(f"  Accession: {r['accession_number']}")
                print(f"  Context: {r['context'][:200]}")
                print()

        elif args.command == "compare":
            comparison = analyzer.compare_tickers(args.tickers)
            print("\nTicker Comparison:\n")
            for ticker, stats in comparison.items():
                print(f"{ticker}:")
                if "error" in stats:
                    print(f"  {stats['error']}")
                else:
                    print(f"  Total Filings: {stats['total_filings']}")
                    print(f"  10-K Reports: {stats['10-K_count']}")
                    print(f"  10-Q Reports: {stats['10-Q_count']}")
                    print(f"  Date Range: {stats['earliest_filing']} to {stats['latest_filing']}")
                    print(f"  Avg Size: {stats['avg_file_size_kb']} KB")
                print()

        elif args.command == "export":
            analyzer.export_to_csv(
                output_path=args.output,
                ticker=args.ticker,
                form_type=args.form
            )

        elif args.command == "recent":
            results = analyzer.find_recent_filings(days=args.days, form_type=args.form)
            print(f"\nFilings from the last {args.days} days:\n")
            if not results:
                print("No filings found.")
            else:
                for r in results:
                    print(f"{r['ticker']} {r['form_type']} ({r['filing_date']}) - {r['file_size_kb']} KB")

        elif args.command == "sizes":
            if not PANDAS_AVAILABLE:
                print("Error: pandas is required for size analysis")
                print("Install with: pip install pandas")
                sys.exit(1)

            stats = analyzer.analyze_filing_sizes(ticker=args.ticker)
            if "error" in stats:
                print(stats["error"])
            else:
                print("\nFiling Size Analysis:\n")
                print(f"Total Filings: {stats['total_filings']}")
                print(f"Average Size: {stats['avg_size_kb']} KB")
                print(f"Min Size: {stats['min_size_kb']} KB")
                print(f"Max Size: {stats['max_size_kb']} KB")
                print(f"Std Dev: {stats['std_size_kb']} KB")

                if "avg_size_by_year" in stats:
                    print("\nAverage Size by Year:")
                    for year, size in stats["avg_size_by_year"].items():
                        print(f"  {year}: {size} KB")

        elif args.command == "mentions":
            results = analyzer.extract_section_mentions(
                keyword=args.keyword,
                ticker=args.ticker,
                count_only=True
            )
            print(f"\nMentions of '{args.keyword}':\n")
            if not results:
                print("No mentions found.")
            else:
                for filing, count in list(results.items())[:20]:
                    print(f"  {filing}: {count} mentions")


if __name__ == "__main__":
    main()
