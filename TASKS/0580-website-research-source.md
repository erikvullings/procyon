# 0580 Websites as a research source: feeds, sitemaps and paging

Status: open
Priority: medium
Subsystem: backend, agent
Depends on: 0578, 0579

## Context
For an overview of a news site or blog, search is not needed: most publish a feed or sitemap. `web_fetch`
returns readable text, but the article extraction can drop the links of a listing page, so the assistant
cannot find the next page.

## Acceptance Criteria
- A `WebsiteSource` in `fm-research` finds articles in a period, in this order: RSS/Atom/JSON feed, sitemap
  (including news sitemaps and sitemap indexes), then a listing page with "next" or "older" links.
- Each article is read in full and stored as `web_article`, with the published date from its metadata
  (JSON-LD, `article:published_time`, `<time>`), canonical URL and language.
- An article without a usable date is kept without `pub_date` and counted in the report.
- `web_fetch` gains an option to return the page's links (text and address) and the next page's address.
- Stays on the given site and path, respects `robots.txt`, spaces out requests and has a page limit.
- A page behind a paywall or login is reported, and its teaser is not stored as the article.
- A site that needs JavaScript is reported as such, pointing to 0583.
- Tests with saved pages on a local test server: each discovery way, paging loops, missing dates, paywall,
  `robots.txt`, a sitemap with many entries.

## Implementation Notes
- Uses the shared web reader from 0578; a local test server needs a test-only way past the public-address rule.
- Limit decompressed sizes of feeds and sitemaps, and expand no external XML entities.
- Canonical URLs drop tracking parameters, since the record id depends on them.

## Agent Notes
- 2027-01-02 claude: planned, not started.
