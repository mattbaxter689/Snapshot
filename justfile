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

# Test the entire application
test-space:
    cargo test --workspace

# Build the entire application
build-space:
    cargo build --workspace

# Run a crate
run crate *args:
    cargo run -p {{crate}} -- {{args}}

# Run a single test for a crate
run-test crate *args:
    cargo test -p {{crate}} {{args}}
