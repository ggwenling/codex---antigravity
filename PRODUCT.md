# Agent 用量台

Extracted from the approved architecture (`docs/architecture-v2.md`). This file does not add a new product. Assumptions are marked.

## What it is

A local, offline ledger of agent token usage. It reads session logs already on the machine. It does not proxy models, store prompts, or sync to a cloud.

## Who it is for

Someone running Codex and Antigravity on their own computer, usually Windows, who wants one workbench for tokens, list-price estimates, and quota snapshots.

## What this surface is

Operate mode. One workbench and a right-hand inspector. The visitor counts, compares, and inspects. The layout, tokens, and six states in architecture §5 are the acceptance standard.

## Not in this version

Live quota probes, `codex app-server`, and the Antigravity `statusLine` installer. Antigravity transcript rows stay activity-only until a local sampling pass proves token fields. No meditation gate.

## Voice

Chinese UI copy from the architecture wireframe. Name the number, the gap, and the next action. Do not invent usage figures in the interface; every figure comes from the Rust ledger.
