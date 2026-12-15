#!/usr/bin/env bash
set -euo pipefail

npm --prefix source/frontend ci --ignore-scripts
npm --prefix source/frontend run build
npm --prefix source/frontend run build-storybook
