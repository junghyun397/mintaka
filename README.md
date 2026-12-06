# mintaka

*Try the live [mintaka WebUI](https://renju.do1ph.in) in your browser.*

(WIP) [Mintaka](https://en.wikipedia.org/wiki/Mintaka) is a computer Renju engine that combines rusty-renju, a high-throughput, strictly rule-compliant Renju engine, with an advanced PVS-based tree search core and an AlphaZero-style policy-value network.

### Kickstart

[mintaka_webui](/mintaka_webui) with [mintaka_server](/mintaka_server)
```shell
docker compose -f mintaka_server/compose.yml up --build
# http://127.0.0.1:8080
```

or

[mintaka text protocol](/mintaka_interface)
```shell
cargo run --release -p mintaka_interface --bin mintaka_text_protocol_renju
# = play h8
# = igen
```

### Crates

- **[rusty_renju](/rusty_renju)**. High-throughput Renju implementation with strict forbidden move detection
- **[mintaka](/mintaka)**. Advanced PVS-based computer Renju engine core
- **[mintaka_trainer](/mintaka_trainer)**. QAT-enabled policy-value network trainer
- **[mintaka_arena](/mintaka_arena)**. Distributed testing and benchmarking toolkit
- **[mintaka_interface](/mintaka_interface)**. stdio interface supporting GTP-like and Piskvork protocols
- **[mintaka_webui](/mintaka_webui)**. WebUI powered by SolidJS and WASM
- **[mintaka_server](/mintaka_server)**. Axum-based HTTP server for the WebUI and [GomokuBot](https://github.com/junghyun397/Gomokubot)
- **[rusty_renju_wasm](/rusty_renju_wasm)**, **[mintaka_wasm](/mintaka_wasm)**. TypeScript–WASM bindings
- **[rusty_renju_c](/rusty_renju_c)**, **[mintaka_image](/mintaka_image)**. C foreign function interface bindings
