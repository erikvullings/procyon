# sendril-research

Research records for the Sendril agent harness: one JSONL format for transcripts, comments, channel
posts and articles, and a collection folder that can be updated again and again without duplicates
and without rewriting what is already there.

One record per line:

```json
{"format":"research/1","id":"youtube_captions:XLcHvJLLaKs","type":"youtube_captions",
 "title":"…","text":"…","url":"https://www.youtube.com/watch?v=XLcHvJLLaKs","language":"nl",
 "channel":{"name":"UC…","title":"…","type":"youtube"},"pub_date":1764201600,"created":1764341240,
 "viewsCount":12453,"segments":[[0,"…"],[14,"…"]]}
```

(On one line in the file.) Unknown values are left out; dates are Unix seconds.

A collection is a folder:

- `*.jsonl`: one file per channel or site, or one file for everything;
- `channels.json`: what is known about each channel, once;
- `collection.json`: the sources, the layout and when each source was last collected completely.

Files written by others without `format` can be updated too. License: MIT.
