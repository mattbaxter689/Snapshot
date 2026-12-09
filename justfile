set dotenv-load := true

# Spin up infrastructure
infra:
    docker compose up -d

test crate:
    cargo test -p {{crate}}
