# mintaka-arena
All scripts must be run from **project root**.

## Web Monitor
```shell
python3 -m mintaka_arena.webui --address localhost:8084
```

## sprt.py Sequential Probability Ratio Tester

```shell
python3 -m mintaka_arena.sprt \
  --workers http://127.0.0.1:8051 \
  --priority high \
  --base-ref 'origin/master@origin/master^' \
  --target-ref origin/master \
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
  --monitor-urls http://localhost:8084 \
  --monitor-title "SPRT Renju Short"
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
  --beta 0.1
```

### SPRT Fixed Nodes

```shell
python3 -m mintaka_arena.sprt \
  --workers http://127.0.0.1:8051 \
  --priority high \
  --base-ref 'origin/master@origin/master^' \
  --target-ref origin/master \
  --base-params "--workers 1 --memory-in-mib 32" \
  --target-params "--workers 1 --memory-in-mib 32" \
  --cpus-per-pair 1 \
  --rule Renju \
  --openings-file openings/renju/short.csv \
  --time-unit Nodes \
  --base-time 0 0 100 \
  --target-time 0 0 100 \
  --max-openings 500 \
  --elo0 -4.0 \
  --elo1 8.0 \
  --alpha 0.2 \
  --beta 0.2
```

## elo.py CI95 ELO Tester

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
  --base-time 120000 0 30000 \
  --target-time 120000 0 30000 \
  --min-openings 500 \
  --max-openings 4000 \
  --base-elo 1000 \
  --target-elo 1000
```

## Arena Remote Worker

### python
```shell
python3 -m mintaka_arena.arena_worker \
  --address 127.0.0.1 \
  --port 8051 \
  --affinity-pool 0 1 2 3 4 5 6 7 \
  --smt-affinity-pool 8 9 10 11 12 13 14 15 \
  --bin-lib /opt/mintaka-arena-bins
```

### Docker
```shell
export ADDRESS=0.0.0.0 PORT=8051
export AFFINITY_POOL="0 1 2 3 4 5 6 7"
export SMT_AFFINITY_POOL="8 9 10 11 12 13 14 15"
docker compose -f mintaka_arena/compose.yml up --build
```
