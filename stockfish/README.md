# Stockfish inside MyChess

This crate compiles [Stockfish](https://stockfishchess.org) 19 (tag `sf_19`,
commit edb0d9db6731067ec50ce619ff372b463bc4dd5d, GPLv3, see `Copying.txt` and
`AUTHORS`) into MyChess, so that no separate program has to be installed.

- `vendor/` is Stockfish's `src/` folder, without `main.cpp`, `Makefile` and
  `universal/`.
- `cpp/shim.cpp` (GPLv3, part of MyChess) runs Stockfish's UCI loop on a thread
  of the app, with `std::cin`/`std::cout` redirected to in-memory queues
  (`src/lib.rs`).

## Changes to Stockfish

Only one file is modified:

- `vendor/nnue/network.cpp`: with `MYCHESS_EMBEDDED` defined, the default
  network is read from `mychess_nnue_data`/`mychess_nnue_size`, set by the
  shim, instead of being embedded with `INCBIN` (so that Apple and Android
  builds can store the network once in the app bundle / APK assets).

## The network

`nn-1a298aa575a0.nnue` (about 100 MB) is not stored in git. `build.rs` (or
`tools/fetch-stockfish-net.sh`) downloads it once into `nets/` from
tests.stockfishchess.org or the official-stockfish/networks repository. Linux
and Windows builds compile it into the executable; macOS and iOS apps carry it
in their bundle, the Android APK in its assets.
