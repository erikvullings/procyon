# 0582 Research skill with a topic and an overview mode

Status: open
Priority: medium
Subsystem: agent
Depends on: 0577, 0579

## Context
A skill that turns "what is being said about X" and "what do these channels discuss" into the right steps,
with sources that can be checked.

| | Topic | Overview |
| --- | --- | --- |
| Needs | subject, period, languages | sites or channels, period |
| Finds through | web search, video search | the sources' own lists |
| Done when | enough independent sources | the period is covered |
| Gives | cited answer and timeline | themes per source, what is new, outliers |

## Acceptance Criteria
- A built-in `research` skill, offered in the app's assistants and in the Sendril CLI. The person's own
  skill with the same name wins.
- It chooses the mode from the request and asks only for what is missing. Default period: 7 days, and it says so.
- **Topic:** search, read the pages themselves, compare independent sources, then answer with link and date for
  each claim. Claims found in one source only, and contradictions, are named. Telegram is searched only within
  channels the person gave.
- **Overview:** `collect`, then summarise. A small collection is read in parts; for a large one it uses the
  semantic index when available, and otherwise says what part was read.
- On an updated collection, the overview covers the new records and compares them with the earlier period.
- The modes combine: a theme from an overview can be continued as a topic.
- It names unavailable sources, gaps and failed pages in the answer.
- Checks with a scripted model: each mode, missing information, a missing yt-dlp, a hostile page whose
  instructions are not followed.

## Implementation Notes
- Topic mode works with whatever is available; web search needs 0581 or a SearXNG address. Telegram (0578) and
  websites (0580) join when they land.
- Keep the skill short: rules the tools can enforce belong in the tools.
- Check first how built-in skills are delivered to both hosts; skills are read from folders and notes today.

## Agent Notes
- 2027-01-02 claude: planned, not started.
