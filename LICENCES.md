# Licences

- **MyChess's own code** (everything outside `stockfish/`) is under the MIT
  licence: see [LICENSE-MIT](LICENSE-MIT).
- **Stockfish 19** (`stockfish/vendor/`, by the Stockfish developers, see
  [stockfish/AUTHORS](stockfish/AUTHORS)) and its NNUE network are under the
  GNU GPL version 3: see [COPYING](COPYING).

The default builds compile Stockfish into the app. As a whole, those builds
are therefore distributed under the **GPL version 3**; their complete source
code is this repository (https://github.com/claziosi/MyChess), at the commit of
each release.

To build MyChess without Stockfish (MIT only, e.g. for a store that does not
accept the GPL): `cargo build --release --no-default-features`.

Changes made to Stockfish for MyChess are listed in
[stockfish/README.md](stockfish/README.md).
