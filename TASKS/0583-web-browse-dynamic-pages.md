# 0583 Read pages that load more by scrolling or clicking

Status: open
Priority: low
Subsystem: agent, backend
Depends on: 0580

## Context
Some sites show articles only with JavaScript, while scrolling or after "Load more". Feeds, sitemaps and
paging (0580) cover many sites without a browser, so this comes last.

## Acceptance Criteria
- A `web_browse { url, scroll?, click_more?, max_items? }` tool that returns the page's text and links after
  loading. The host repeats the scrolling or clicking and removes duplicates: one call, not one model turn per
  scroll.
- It stops at `max_items`, a time limit, or when nothing new appears, and says which.
- It clicks only controls that load more content, never submits forms, and ends up on no other site.
- Uses an optional browser over the DevTools protocol: an installed Obscura or Chrome. Without one, the tool says
  what to install.
- Always a fresh, temporary profile: never the person's own profile, cookies or logins.
- The 0363 network rules hold for every request of the page, not only the first address.
- CAPTCHAs and bot checks are reported and not worked around. No stealth mode.
- 0580 can use it for sites that need JavaScript.
- Tests with local pages: endless scrolling, a "Load more" button, a button that submits a form, a page that
  requests a private address.

## Implementation Notes
- Obscura 0.2.0 blocks private addresses by default and has `serve` (DevTools protocol); Chrome does not block
  them, so its requests must be intercepted. Refuse a browser for which the rule cannot be enforced.
- General browsing (logins, forms, free clicking) stays with skills and MCP servers.
- Measure on some real sites how often 0580 falls short before building this.

## Agent Notes
- 2027-01-02 claude: planned, not started.
