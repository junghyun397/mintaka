variable "VERSION" {
  default = ""
}

variable "PLATFORMS" {
  default = {
    linux-x86-64   = "x86_64-unknown-linux-gnu"
    windows-x86-64 = "x86_64-pc-windows-gnu"
    linux-aarch64 = "aarch64-unknown-linux-gnu"
  }
}

variable "CPU_FLAGS" {
  default = {
    v3           = "-C target-cpu=x86-64-v3"
    v3-vnni      = "-C target-cpu=x86-64-v3 -C target-feature=+avxvnni"
    v4-vnni      = "-C target-cpu=x86-64-v4 -C target-feature=+avx512vnni"
    dotprod      = "-C target-feature=+neon,+dotprod,+fp16"
    dotprod-i8mm = "-C target-feature=+neon,+dotprod,+fp16,+i8mm"
  }
}

function "build_args" {
  params = [platform, isa]
  result = {
    RUST_TARGET = PLATFORMS[platform]
    RUSTFLAGS   = CPU_FLAGS[isa]
    ARTIFACT    = "mintaka-${VERSION != "" ? "${VERSION}-" : ""}${platform}-${isa}"
  }
}

group "default" {
  targets = ["x86-64-v3", "x86-64-v4-vnni", "aarch64-dotprod"]
}

target "base" {
  context    = "."
  dockerfile = "build/release.Dockerfile"
  output     = ["type=local,dest=artifacts/release"]
}

target "x86-64-v3" {
  inherits = ["base"]
  matrix = {
    platform = ["linux-x86-64", "windows-x86-64"]
    isa      = ["v3", "v3-vnni"]
  }
  name = "mintaka-${platform}-${isa}"
  args = build_args(platform, isa)
}

target "x86-64-v4-vnni" {
  inherits = ["base"]
  matrix = {
    platform = ["linux-x86-64", "windows-x86-64"]
  }
  name = "mintaka-${platform}-v4-vnni"
  args = build_args(platform, "v4-vnni")
}

target "aarch64-dotprod" {
  inherits = ["base"]
  matrix = {
    isa = ["dotprod", "dotprod-i8mm"]
  }
  name = "mintaka-linux-aarch64-${isa}"
  args = build_args("linux-aarch64", isa)
}
