# mintaka

*Try the live [mintaka WebUI](https://renju.do1ph.in) in your browser.*

(WIP) [Mintaka](https://en.wikipedia.org/wiki/Mintaka) is a computer Renju engine that combines rusty-renju, a high-throughput, strictly rule-compliant Renju engine, with an advanced PVS-based tree search core and an AlphaZero-style policy-value network.

### Kickstart

[mintaka_webui](/mintaka_webui) with [mintaka_server](/mintaka_server)
```shell
docker compose up --build
# http://localhost:8085
```

or

[mintaka text protocol](/mintaka_interface)
```shell
cargo run --release -p mintaka_interface --bin mintaka_text_protocol_renju
# = play h8
# = igen
```

### Index

- **[rusty_renju](/rusty_renju)**[^cargo]. High-throughput Renju implementation with strict forbidden move detection
- **[mintaka](/mintaka)**[^cargo]. Advanced PVS-based computer Renju engine core
- **[mintaka_trainer](/mintaka_trainer)**[^uv]. QAT-enabled policy-value network trainer
- **[mintaka_arena](/mintaka_arena)**[^uv]. Distributed testing and benchmarking toolkit
- **[mintaka_interface](/mintaka_interface)**[^cargo]. stdio interface supporting GTP-like and Piskvork protocols
- **[mintaka_webui/mintaka_provider](/mintaka_webui/mintaka_provider)**[^pnpm], **[mintaka_webui/app](/mintaka_webui/app)**[^pnpm]. WebUI powered by SolidJS and WASM
- **[mintaka_server](/mintaka_server)**[^cargo]. Axum-based HTTP server for the WebUI and [GomokuBot](https://github.com/junghyun397/Gomokubot)
- **[rusty_renju_wasm](/rusty_renju_wasm)**[^cargo], **[mintaka_wasm](/mintaka_wasm)**[^cargo]. TypeScript–WASM bindings
- **[rusty_renju_c](/rusty_renju_c)**[^cargo][^uv], **[mintaka_image](/mintaka_image)**[^cargo]. C foreign function interface bindings

[^cargo]: Cargo Crate
[^uv]: Python Package
[^pnpm]: pnpm Package
