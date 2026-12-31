---
title: Diagnose pointer picking
description: Log which overlapping character receives a click in Shared World.
sidebar:
  order: 312
related:
  - ../../settings-and-support/drag-hit-area/
---

In Environment > Window Rendering, enable Log pointer picking & Z-depth debug info. With the Shared World renderer, reproduce the click that picks the wrong character. The renderer log records overlapping candidates, depth, and the chosen character.

Disable the option after the check, especially if you are testing a sequence of clicks.
