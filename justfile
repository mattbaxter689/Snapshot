set dotenv-load := true

# Spin up infrastructure
infra:
    docker compose up -d

# test database idempotency for postgres
[group('startup-tests')]
pg_test:
    cargo test --test postgres_test

# test the storage roundtrip and loading to datafusion
[group('startup-tests')]
storage_test:
    cargo test --test storage_test

# The orchestrator for the startup tests
[group('startup-tests')]
test_startup:
    pg_test
    storage_test
