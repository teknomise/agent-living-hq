#!/bin/bash
# format + lint in the container copy, then copy ONLY the formatted .rs files back
NAME=ahq-r2b-fmt TARGET=${TARGET:-$SP/target} $SP/run.sh '[ -d /cargohome/rustup ] || cp -r /usr/local/rustup /cargohome/rustup; export RUSTUP_HOME=/cargohome/rustup; cargo fmt --version >/dev/null 2>&1 || rustup component add rustfmt clippy 2>&1 | tail -2; cargo fmt; cargo clippy --locked --all-targets 2>&1 | tee /work/clippy.txt | grep -E "^(warning|error)|-->|^  *\||^ *= " | tail -${LINES_MAX:-70}'
rsync -rc --include='*/' --include='*.rs' --exclude='*' --no-owner --no-group $SP/work_ahq-r2b-fmt/backend/src $SP/work_ahq-r2b-fmt/backend/tests /usr/local/share/ai-projects/agent-living-hq/backend/
