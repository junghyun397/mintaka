# mintaka-arena

## Examples

### Local SPRT

```shell
python3 -m mintaka_arena.sprt \
  --workers local=2 \
  --base-ref 'origin/master@origin/master^' \
  --target-ref origin/master \
  --openings-file /dev/stdin <<'CSV'
h8h7h10
h8i9i7
CSV
```

### SPRT Short

```shell
python3 -m mintaka_arena.sprt \
  --workers http://127.0.0.1:8051 \
  --priority high \
  --base-ref 'origin/master@origin/master^' \
  --target-ref origin/master \
  --base-patch patches/base.patch \
  --target-patch patches/target.patch \
  --base-features neural-eval \
  --target-features neural-eval \
  --base-params "--workers 1 --memory-in-mib 32" \
  --target-params "--workers 1 --memory-in-mib 32" \
  --cpus-per-pair 1 \
  --rule Renju \
  --openings-file openings/renju/short.csv \
  --time-unit Clock \
  --base-time 500 20 0 \
  --target-time 500 20 0 \
  --max-openings 500 \
  --elo0 -4.0 \
  --elo1 8.0 \
  --alpha 0.2 \
  --beta 0.2 \
  --monitor-urls http://localhost:8084
```

### SPRT Long

```shell
python3 -m mintaka_arena.sprt \
  --workers http://127.0.0.1:8051 \
  --priority normal \
  --base-ref 'origin/master@origin/master^' \
  --target-ref origin/master \
  --base-params "--workers 1 --memory-in-mib 32" \
  --target-params "--workers 1 --memory-in-mib 32" \
  --cpus-per-pair 1 \
  --rule Renju \
  --openings-file openings/renju/long.csv \
  --time-unit Clock \
  --base-time 10000 300 0 \
  --target-time 10000 300 0 \
  --max-openings 2000 \
  --elo0 0.0 \
  --elo1 10.0 \
  --alpha 0.1 \
  --beta 0.1 \
  --metadata-path sprt-long.json \
  --jsonl-path sprt-long-pairs.jsonl \
  --monitor-title "tItLe" \
  --monitor-urls http://localhost:8084 http://localhost:8083
```

### SPRT Fixed Nodes

```shell
python3 -m mintaka_arena.sprt \
  --workers 'http://127.0.0.1:8051?workers=4' \
  --base-ref 'origin/master@origin/master^' \
  --target-ref origin/master \
  --openings-file openings/renju/short.csv \
  --time-unit Nodes \
  --base-time 0 0 100 \
  --target-time 0 0 100 \
  --max-openings 500 \
  --draw-in 150 \
  --log-level DEBUG
```

### ELO

```shell
python3 -m mintaka_arena.elo \
  --workers 'http://test-server-1:8051?workers=8' 'http://test-server-2:8051?workers=8' local=8 \
  --priority low \
  --base-ref origin/master \
  --target-ref "$(bash mintaka_arena/checkpoint.sh)" \
  --base-params "--workers 1 --memory-in-mib 256" \
  --target-params "--workers 1 --memory-in-mib 256" \
  --cpus-per-pair 1 \
  --rule Renju \
  --openings-file openings/renju/long.csv \
  --time-unit Clock \
  --base-time 18000 0 5000 \
  --target-time 18000 0 5000 \
  --min-openings 10000 \
  --max-openings 12000
```

### ELO Piskvork

```shell
log_regex='DEBUG status score=(?P<score>-?\d+), .*depth=(?P<seldepth>\d+), total_nodes_in_1k=(?P<knodes>\d+)'

python3 -m mintaka_arena.elo \
  --workers local=4 \
  --bin-lib /opt/mintaka-arena-bins \
  --base-path base/pbrain-mintaka_renju-15 \
  --target-path target/pbrain-mintaka_renju-15 \
  --base-protocol piskvork \
  --target-protocol piskvork \
  --base-init-commands "INFO THREAD_NUM 1" "INFO MAX_MEMORY 268435456" \
  --target-init-commands "INFO THREAD_NUM 1" "INFO MAX_MEMORY 268435456" \
  --base-log-regex "$log_regex" \
  --target-log-regex "$log_regex" \
  --rule Renju \
  --openings-file openings/renju/short.csv \
  --base-time 30000 0 1000 \
  --target-time 30000 0 1000 \
  --min-openings 100 \
  --max-openings 500
```

### Remote SPRT

```shell
python3 -m mintaka_arena.sprt \
  --workers http://127.0.0.1:8051 \
  --base-ref origin/master \
  --target-path candidate/mintaka_text_protocol_renju \
  --openings-file openings/renju/short.csv \
  --base-time 500 20 0 \
  --target-time 500 20 0 \
  --max-openings 500
```

### Resume

```shell
python3 -m mintaka_arena.sprt \
  --resume \
  --metadata-path sprt-long.json \
  --jsonl-path sprt-long-pairs.jsonl \
  --workers http://127.0.0.1:8051 \
  --monitor-urls http://localhost:8084
```

## Distributed Testing

### Python Worker

```shell
python3 -m mintaka_arena.arena_worker \
  --address 127.0.0.1 \
  --port 8051 \
  --affinity-pool 0 1 2 3 4 5 6 7 \
  --smt-affinity-pool 8 9 10 11 12 13 14 15 \
  --log-level INFO \
  --bin-lib /opt/mintaka-arena-bins
```

### Docker Worker

```shell
export ADDRESS=0.0.0.0 PORT=8051
export MAX_WORKERS=8
# unset MAX_WORKERS
# export AFFINITY_POOL="0 1 2 3 4 5 6 7"
# export SMT_AFFINITY_POOL="8 9 10 11 12 13 14 15"
docker compose -f mintaka_arena/compose.yml up --build
```

## Web Monitor

```shell
python3 -m mintaka_arena.webui --address localhost:8084
```
