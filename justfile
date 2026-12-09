set dotenv-load := true

# Spin up infrastructure
infra:
    docker compose up -d

# Test a specific crate
test crate:
    cargo test -p {{crate}}

# build a specific crate
build crate:
    cargo build -p {{crate}}

test-space:
    cargo test --workspace

build-space:
    cargo build --workspace
