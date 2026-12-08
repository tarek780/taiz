# Instructions for all contributors and coding agents

## 1. Source of truth

The repository is the source of truth. Do not rely on prior chat sessions, hidden
context, or assumptions. Read the relevant project documents and work package before
changing files.

## 2. Project principles

- Rust-first, Linux-first, reuse-first.
- Pingora is the initial data-plane engine, not the owner of product architecture.
- Pingora-specific types and APIs must remain inside the Pingora adapter crate.
- Product-owned contracts and domain models must not expose Pingora types.
- Keep performance-critical data-plane code in Rust.
- Prefer mature, maintained, tested dependencies over unnecessary reinvention.
- Do not add dependencies without recording purpose, version, license, maintenance
  status, security considerations, and replacement strategy.
- Do not introduce AI functionality into the product.
- UI and marketplace functionality are out of scope for the initial core.
- Do not create speculative crates. Split crates only when a real responsibility,
  dependency boundary, and test boundary justify the split.

## 3. Work package discipline

Before implementation:
1. Read `WORK_PACKAGE_INDEX.md`.
2. Read the assigned package's `SPEC.md`, `TASK.md`, `TESTS.md`, and `STATUS.md`.
3. Verify every prerequisite is Accepted.
4. Confirm the files you may change.
5. Identify shared contracts that must remain unchanged.

During implementation:
- Stay within the package scope.
- Do not silently change public contracts, architecture decisions, or dependency
  versions.
- Do not modify unrelated files.
- Do not claim tests passed unless they were actually run.
- Do not hide failing tests or weaken tests merely to obtain a green result.
- Avoid `unwrap()` and `expect()` in production paths. If used in tests or
  demonstrably infallible contexts, explain why.
- No blocking I/O, unbounded queues, or unbounded work in hot paths.
- Preserve bounded resource use and explicit timeout/error behavior.
- Do not add functionality not requested by the package.

If a requirement is ambiguous or conflicts with an accepted decision, stop the
affected change and create a decision proposal. Do not guess silently.

After implementation:
- Run the exact tests and checks required by the package.
- Record commands, outcomes, environment, and known limitations.
- Update `STATUS.md` and `HANDOFF.md`.
- Mark a package `Review Required`, not `Accepted`. Acceptance requires review
  against its acceptance criteria.

## 4. Parallel work

Work packages may be executed sequentially or in parallel only when:
- all prerequisites are Accepted;
- their file ownership does not conflict;
- their contracts are stable;
- integration risks are understood.

No fixed number of agents or fixed agent roles are assumed. A task may be handed to
any developer or coding agent at any time.

## 5. Dependency and license policy

Before adding a dependency, inspect the exact crate/package and version, its license
metadata and license files, transitive dependencies, maintenance activity, security
posture, platform support, and performance relevance. Do not infer a crate's license
from its parent repository.

Record the decision in `DEPENDENCY_REGISTRY.md`. If the evidence is incomplete,
mark the dependency as provisional and do not treat it as approved.

Do not copy upstream source code without complying with its license and notices.
Prefer upstream integration over a long-lived fork.

## 6. Architecture change process

An accepted decision may only be changed through a documented proposal in
`decisions/proposals/`. The proposal must explain:
- current decision;
- reason for change;
- alternatives considered;
- compatibility and migration impact;
- security, performance, and operational impact;
- tests required.

Update `DECISIONS.md` only after the proposal is reviewed and accepted.

## 7. Completion definition

A package is complete only when:
- implementation matches its scope and contracts;
- required tests pass;
- relevant regression tests pass;
- dependency and license records are current;
- documentation and handoff are complete;
- review has accepted the work.
