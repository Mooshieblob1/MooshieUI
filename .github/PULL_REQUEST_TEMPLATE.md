## Summary

<!-- What does this change do, and why? -->

## Linked issue

Closes #

## How this fits the project scope

<!-- One or two sentences tying this to docs/SCOPE.md. Required. -->

## MCP decision

<!-- Does this affect the opt-in MCP server? Note any setups::snapshot / Overrides / tool changes, or "No MCP changes needed." -->

## Guideline checklist

- [ ] i18n: any new user-facing strings are added to ALL files in `src/lib/locales/`, with matching `{placeholder}` names, and replaced keys are removed.
- [ ] a11y: interactive elements are keyboard- and screen-reader-accessible.
- [ ] Security & pinning: any new third-party custom nodes or model weights are pinned to a reviewed commit SHA and SHA-256 hash (no unpinned live updaters), and any new `webserver.rs` commands use the right role tier.
- [ ] Docs: user-facing changes are documented in `docs/` (and the wiki if applicable).
- [ ] I ran `npm run check` locally and addressed issues in the files I changed.
- [ ] This change is within the scope described in `docs/SCOPE.md`.
