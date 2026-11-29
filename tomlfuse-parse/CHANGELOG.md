# Changelog

## 0.0.1-rc.1 (2026-11-29)

### feat

- feat: make a `Node` by `Default` as `Node::EMPTY` `72ad12a`
- feat: lend the parser its index and look entries up by dotted key `cefd5bd`
- feat: take the index as a `Lend` of nodes and refuse with `Exhausted` `c3f36f4`
- feat: look an entry up by a dotted key read the way TOML writes one `c107d97`
- feat: add `tomlfuse-parse`, a reader of toml with no std or allocator `45f435f`
- feat: add `tomlfuse-parse`, a reader of TOML with no std or allocator `4946719`

### fix

- fix: re-export the lend, take it in any state, refuse a trailing space `afa97b0`
- fix: leave no unused source under the `hash_tie` fault `e45d0e8`

### docs

- docs: ready the three crates for their release candidates `24a36bd`
- docs: rewrite the parser readme and tagline for its first release `8c2de04`
- docs: point the parser readme at the re-exported contracts `5571de6`
- docs: cite the re-exported `Lend` and rewrap the `Node` doc `7319f07`

### chore

- chore: bring the tree to what the release gate asks `87c3b17`

### test

- test: tie a default node to `Node::EMPTY` `163d516`
- test: tie a default node to `Node::EMPTY` `5692b39`
- test: reuse a dirty lend and refuse a trailing space in a path `3ebbda2`
- test: lend the index through `Lend` and refuse with `Exhausted` `babcd0c`
- test: hold the float decoder to core and the tie path to the crate `713ec87`
- test: hold the float decoder to core at every length a float needs `f74824b`
- test: show the colliding pair meets the tie path in the crate `9605763`
- test: hold the float decoder to core's parser over random bit patterns `8693f83`
- test: hold `tomlfuse-parse` to toml-test and to every bound it claims `be65f2c`

### other

- style: format the workspace `1dca8ae`
