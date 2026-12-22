# Circle flags

The round country flags on the dashboard's exit badge, as FlClash v0.9.7 shows them
(`lib/views/dashboard/widgets/current_outbound_exit.dart`).

Source: the `circle_flags` 7.0.0 package from pub.dev, `assets/svg/` — the version and
archive FlClash v0.9.7 locks (`pubspec.lock` sha256
`aa4adae6565cecfc9fbfcb1336bcbabce718c0b0799d4b1bae7ad7e94ad05b75`).
Repository: https://github.com/cedvdb/flutter_circle_flags

License: MIT, Copyright (c) 2021-2030 Cedric Vanden Bosch, see [LICENSE](LICENSE).

Changes: as FlClash's `_CircleFlagLoader` does, each file's round mask is replaced by a
clip path of the same circle. The artwork is otherwise unchanged. `src/circle_flags.rs`
lists the files.
