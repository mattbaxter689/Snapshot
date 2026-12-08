#!/usr/bin/env bash
# Stage 1: are Postgres and SeaweedFS up, reachable, and usable?
set -euo pipefail
cd "$(dirname "$0")/.."
set -a; source .env; set +a

echo "== Postgres"
docker compose exec -T postgres psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -tAc "select 'postgres ok: ' || version()"

echo "== S3 round trip (put, get, delete) through the S3 gateway"
docker compose run --rm --no-deps --entrypoint /bin/sh s3-init -c '
  set -e
  E="--endpoint-url http://seaweedfs:8333"
  echo "hello snapshot" > /tmp/probe.txt
  aws $E s3 cp /tmp/probe.txt s3://'"$S3_BUCKET"'/_probe/probe.txt
  aws $E s3 cp s3://'"$S3_BUCKET"'/_probe/probe.txt - | grep -q "hello snapshot"
  aws $E s3 rm s3://'"$S3_BUCKET"'/_probe/probe.txt
  echo "s3 ok"
'
echo "Stage 1 passed"

