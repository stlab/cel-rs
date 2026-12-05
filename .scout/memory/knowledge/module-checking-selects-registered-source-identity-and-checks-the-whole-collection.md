---
title: "Module checking selects registered source identity and checks the whole collection"
entity_type: decision
confidence: 0.97
created: 2026-10-27T02:09:16Z
last_accessed: 2026-10-27T02:09:16Z
last_reinforced: 2026-10-27T02:09:16Z
access_count: 1
sources:
  - "adam-lang/src/module/checking.rs:48-87"
  - "adam-lang/src/module/checking.rs:359-369"
  - "adam-lang/src/checking.rs:24-135"
  - "adam-lang/src/checking/metadata.rs:267-275"
  - "adam-lang/src/type_registry.rs:333-339"
  - "adam-lang/src/module/checking/structure.rs:18-54"
  - "adam-lang/src/module/checking/structure.rs:482-507"
tags: ["parameterized-sheets", "module-checking", "source-identity", "ownership", "nonexecution"]
tier: knowledge
---

# Module checking selects registered source identity and checks the whole collection

The parameterized-sheet checker takes `check_module(&ModulePath, &ModuleSet, &TypeRegistry, &OpLookup)`, not an unassociated `ast::Module`: the registered collection owns the unique AST/source identity. A valid selected path checks every registered definition, including unrelated unused definitions; unknown selection produces a source-free diagnostic.

Checking projects runtime registrations into a data-only environment and checks expressions without executable emission. It never invokes host defaults, constructors, emitters, initializers, methods, filters, requirements, match expressions, or template factories. Imported environments use the same semantic checker. Missing metadata preserves independently decidable diagnostics and marks incomplete checking explicitly.

Adam entry points take `AdamCheckingEnvironment`, which owns a CEL catalog and sorted explicit Adam storage leaf IDs. Project membership only from actual `TypeRegistry` leaf registrations, never from CEL capabilities, operation signatures, or type-function descriptors. Check every known leaf of stored array, tuple, and callable shapes even beside unresolved siblings. Missing membership is definite under complete metadata and incomplete when application metadata is unavailable. Temporary ranges remain legal; storage membership does not grant default construction or equality.

Schema 2 requires `environment: { cel: <CEL description>, cellTypes: <leaf ID array> }` and checker contract `cel-adam-checking/2`. Both fields are required; unknown/duplicate fields, unknown/duplicate membership IDs, and older layouts are errors. Native bindings belong to `environment.cel()`, not the Adam wrapper or another catalog. Reimport needs a fresh matching binding. Keep whole-snapshot pinning, replacement, failed-refresh ownership and independent diagnostics unchanged.

Structural checking validates guard independence statically through the shared `adam-rs` dependency graph. It caches each definition/source-mask specialization, projects ordinary and guard-bearing boundary reachability, and retains nested private-write effects through synthetic write entries. Distinct uses do not share private model-cell identities. Equivalent failures have deterministic representative definition/use labels rather than exponentially duplicated occurrence diagnostics. Work depends on distinct specializations and compact local graphs; different source masks can still increase the specialization count. Whole-graph solvability, value-dependent checks, and callback success remain runtime responsibilities.

Runtime compilation remains separate: borrowed checked plans must become owning immutable recipes before repeatable `'static` factories capture them. Do not retain references into a consumed `ModuleSet` or clone live execution state.

Evidence: `adam-lang/src/module/checking.rs:48-87` public entry and data-only projection; `adam-lang/src/module/checking.rs:359-369` collection validation; `adam-lang/src/checking.rs:24-135` explicit Adam environment and recursive membership traversal; `adam-lang/src/type_registry.rs:333-339` actual registry membership; `adam-lang/src/checking/metadata.rs:267-275` strict nested wire envelope; `adam-lang/src/module/checking/structure.rs:18-54` specialization and summary facts; `adam-lang/src/module/checking/structure.rs:482-507` shared cache validation. Design rationale: a path-selected checker avoids guessing which registered source an external AST replaces.

Related: [[issue-29-means-typed-parameterized-sheet-composition-not-equation-inference.md|Parameterized-sheet design]] defines composition semantics. [[lsp-isolates-dependency-groups-before-whole-collection-module-checks.md|LSP dependency isolation]] scopes collections for diagnostics. [[conditional-construction-errors-need-native-identity-context-to-retain-the-failed-child-source.md|Conditional construction provenance]] covers failures deferred until instantiation.
