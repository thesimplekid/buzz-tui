#!/usr/bin/env bash
set -euo pipefail

cargo test --release benchmark_cold_warm_sidebar_channel_and_refresh_reads \
  -- --ignored --nocapture
