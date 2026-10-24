# General coding conventions

- Read the relevant architecture and language guidance before modifying implementation.
- Preserve one canonical owner for each configuration value, policy, and contract.
- Modularity always: discover child components by their documented shape; follow the discovery and trust requirements in `architecture.md`.
- Prefer small, cohesive modules with explicit responsibility over forwarding wrappers.
- Do not invent mandatory source languages or scaffolding for a language-agnostic template.
- Validate changed behavior with focused tests; distinguish tested facts from unverified assumptions.
- Design out breakpoints: assert only when absolutely necessary within protected `pcall` logic; rely on strict design, guards, and preflight validation rather than scattershot asserts.
- Never bypass validation, receipt, or authorization checks to make CI pass.
- Do not commit generated artifacts, secrets, or the local `AGENTS.md` index.
