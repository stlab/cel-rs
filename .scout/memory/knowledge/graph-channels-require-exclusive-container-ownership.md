---
title: "Graph Channels Require Exclusive Container Ownership"
entity_type: discovery
confidence: 0.97
created: 2026-10-28T23:42:19Z
last_accessed: 2026-10-28T23:42:19Z
last_reinforced: 2026-10-28T23:42:19Z
access_count: 1
sources:
  - "adam-lang-book-live/src/lib.rs:525-537"
  - "adam-lang-book-live/src/lib.rs:725-734"
  - "adam-lang-book-live/src/lib.rs:761-770"
  - "adam-graph-ui/src/channel.js:13-24"
tags: ["graph", "ownership", "live-book", "bootstrap", "identity"]
tier: knowledge
---

# Graph Channels Require Exclusive Container Ownership

A graph container ID identifies one active channel owner, not an example source. `runGraphChannel` retires the previous owner when another owner opens the same ID (`adam-graph-ui/src/channel.js:13-24`). Each live-book `mount` creates a separate VirtualDom (`adam-lang-book-live/src/lib.rs:761-770`). Its root creates a `BookGraph` for every supplied graph ID, and each accepted snapshot reaches a `GraphView` (`adam-lang-book-live/src/lib.rs:525-537,725-734`). Therefore assigning the same graph IDs to two inspector roots makes otherwise independent instances replace each other's channel and drive the same graph. Copying their graph-ID arrays does not establish independent ownership. Validate unambiguous inspector-to-container associations before mounting; one inspector may legitimately drive several distinct containers. Repeated source text is not itself invalid: distinct instances need distinct identities, while intentional replacement must retire the old owner.
