---
title: "Conditional Evaluation Failure Must Not Activate The Default Branch"
entity_type: pattern
confidence: 0.99
created: 2026-10-29T01:40:49Z
last_accessed: 2026-10-29T01:40:49Z
last_reinforced: 2026-10-29T01:40:49Z
access_count: 1
sources:
  - "adam-graph-ui/src/data.rs:328-358"
  - "adam-graph-ui/src/data.rs:379-398"
  - "adam-graph-ui/assets/graph.js:888-897"
  - "adam-graph-ui/assets/graph.js:970-971"
tags: ["graph", "conditionals", "error-handling", "ui"]
tier: knowledge
---

# Conditional Evaluation Failure Must Not Activate The Default Branch

Graph branch activity distinguishes an evaluation failure from a successfully selected default. Preserve the outer optional evaluation result when computing default activity: `active_branch.map(|active| active.is_none())` yields unknown for failure, rather than treating failure as a missing named match and activating the default. Every control link has `branch_active: None` after a conditional evaluation error; a successful named/default decision yields explicit Boolean activity.

The JavaScript consumer marks targets active only for truthy `branch_active` and gives unknown control links the inactive presentation. Keep the Rust producer and this consumer consistent; flattening away the failure state can make a failed sheet look successfully evaluated. The failure regression changes a valid conditional divisor to zero and verifies that the owned diagnostic survives discarding the failed candidate. It does not inspect a graph after failure. Historical Begin browser verification confirmed that one active/one inactive link became two inactive links after failure; that observation is not fresh verification of the extracted graph crate.

Sources: `adam-graph-ui/src/data.rs:328-358`, `adam-graph-ui/src/data.rs:379-398`, `adam-graph-ui/assets/graph.js:888-897`, `adam-graph-ui/assets/graph.js:970-971`.
