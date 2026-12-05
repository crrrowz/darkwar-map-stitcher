## Summary
Describe the change and why it is needed.

## Related Issue / Decision
- Issue: #
- Decision(s) referenced (if any): D...

## Checks
- [ ] `cargo fmt --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `pnpm --dir apps/desktop lint`
- [ ] `pnpm --dir apps/desktop test`
- [ ] `pnpm --dir apps/desktop build`

## Boundary & Safety Checklist
- [ ] Adheres to **D3** (viewing aid only: pixel capture + map panning only).
- [ ] Core changes stay pure in `crates/mapstitch-core` (`purity_guard.rs` passes).
- [ ] UI changes use `src/lib/ipc.ts`, logical RTL CSS, and synced EN/AR strings (`guards.test.ts` passes).
- [ ] No private data, `output/`, or `recordings/` committed.
