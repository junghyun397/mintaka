# mintaka

*Try the live [mintaka WebUI](https://renju.do1ph.in) in your browser.*

mintaka is a high-performance Renju engine that exploits the fundamental structure of Renju.
Powered by [rusty-renju](/rusty_renju), which provides strict rule analysis even in highly complex positions, mintaka integrates a modern PVS-based search core with a tiny value-policy neural evaluator to achieve both strength and speed.

Compatibility with various Gomoku GUIs is provided through the Piskvork protocol, and [mintaka’s own GTP-like text protocol](/mintaka_interface/mintaka-text-protocol.md) is also supported. Accelerated using [Portable SIMD](https://doc.rust-lang.org/std/simd/index.html), mintaka runs especially fast on modern hardware with support for AMD64 BMI2 and AVX-VNNI or AArch64 dotprod. 

### Getting Started

[mintaka_webui](/mintaka_webui) with [mintaka_server](/mintaka_server)
```shell
docker compose -f build/compose.yml up
# http://localhost:8085
```

or

[mintaka text protocol](/mintaka_interface/mintaka-text-protocol.md)
```shell
cargo run --release -p mintaka_interface --bin mintaka_text_protocol_renju --features neural-eval-renju
# time turn 1000
# play h8
# igen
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

*Source code from 2019-2022 is available on [GomokuBot](https://github.com/junghyun397/Gomokubot). Source code from before 2023 is stored on scala branch.*

[^cargo]: Cargo Crate
[^uv]: Python Package
[^pnpm]: pnpm Package
