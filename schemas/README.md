# Configuration schemas

Canonical reusable publication schemas are owned by CI-Packages and copied here for offline AJV validation and editor completion. Current publication contracts are pinned to CI-Packages commit `25fb03feb677e0039d95e93d54b318a6e7d04feb`. Each migrated configuration declares a relative `$schema`. Unknown properties and invalid destinations fail validation, and the test suite exercises valid and invalid fixtures.

Project-owned settings under `config/` are not replaced by template upgrades. The current examples for DevForum and Roblox are disabled, have no remote resource IDs, and cannot publish anything. Set project-specific paths and destinations when implementing the corresponding publisher. This first migration establishes the schema convention; legacy config types and state migration are separate work.
