# Third-party licences

Orpheus is licensed under the GNU General Public License, version 3 or later (see LICENSE).
It is built from the open-source Rust libraries below, each under its own licence. All of them
are compatible with the GPLv3. Slint is used under its GPLv3 option.

The full text of each licence is included with the library's source (for example in
`~/.cargo/registry/src` after a build) and at the repository linked.

Orpheus can also use these separately installed programs at run time, which keep their own
licences: FFmpeg (LGPL/GPL), LADSPA plugins such as swh-plugins (GPL), libsmbclient from Samba
for network shares (GPL-3.0-or-later; https://www.samba.org), and the bundled SQLite engine
(public domain).

This list was generated with `cargo tree -e normal`.

| Library | Version | Licence | Source |
|---|---|---|---|
| ab_glyph | v0.2.32 | Apache-2.0 | https://github.com/alexheretic/ab-glyph |
| ab_glyph_rasterizer | v0.1.10 | Apache-2.0 | https://github.com/alexheretic/ab-glyph |
| accesskit | v0.25.2 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| accesskit_atspi_common | v0.21.1 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| accesskit_consumer | v0.39.2 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| accesskit_unix | v0.24.1 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| accesskit_winit | v0.34.2 | Apache-2.0 | https://github.com/AccessKit/accesskit |
| adler2 | v2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| ahash | v0.8.12 | MIT OR Apache-2.0 | https://github.com/tkaitchuck/ahash |
| aho-corasick | v1.1.5 | Unlicense OR MIT | https://github.com/BurntSushi/aho-corasick |
| allocator-api2 | v0.2.21 | MIT OR Apache-2.0 | https://github.com/zakarumych/allocator-api2 |
| alsa | v0.9.1 | Apache-2.0/MIT | https://github.com/diwic/alsa-rs |
| alsa-sys | v0.3.1 | MIT | https://github.com/diwic/alsa-sys |
| annotate-snippets | v0.12.18 | MIT OR Apache-2.0 | https://github.com/rust-lang/annotate-snippets-rs |
| anstream | v1.0.0 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| anstyle | v1.0.14 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| anstyle-parse | v1.0.0 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| anstyle-query | v1.1.5 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| anyhow | v1.0.104 | MIT OR Apache-2.0 | https://github.com/dtolnay/anyhow |
| arboard | v3.7.0 | MIT OR Apache-2.0 | https://github.com/1Password/arboard |
| arc-swap | v1.9.5 | MIT OR Apache-2.0 | https://github.com/vorner/arc-swap |
| arrayref | v0.3.9 | BSD-2-Clause | https://github.com/droundy/arrayref |
| arrayvec | v0.7.8 | MIT OR Apache-2.0 | https://github.com/bluss/arrayvec |
| as-raw-xcb-connection | v1.0.1 | MIT OR Apache-2.0 | https://github.com/psychon/as-raw-xcb-connection |
| ascii | v1.1.0 | Apache-2.0 OR MIT | https://github.com/tomprogrammer/rust-ascii |
| ashpd | v0.11.1 | MIT | https://github.com/bilelmoussaoui/ashpd |
| async-broadcast | v0.7.2 | MIT OR Apache-2.0 | https://github.com/smol-rs/async-broadcast |
| async-channel | v2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-channel |
| async-executor | v1.14.1 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-executor |
| async-fs | v2.2.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-fs |
| async-io | v2.6.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-io |
| async-lock | v3.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-lock |
| async-net | v2.0.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-net |
| async-process | v2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-process |
| async-recursion | v1.2.0 | MIT OR Apache-2.0 | https://github.com/dcchut/async-recursion |
| async-signal | v0.2.14 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-signal |
| async-task | v4.7.1 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-task |
| async-trait | v0.1.92 | MIT OR Apache-2.0 | https://github.com/dtolnay/async-trait |
| atomic-waker | v1.1.2 | Apache-2.0 OR MIT | https://github.com/smol-rs/atomic-waker |
| atspi | v0.29.0 | Apache-2.0 OR MIT | https://github.com/odilia-app/atspi |
| atspi-common | v0.13.0 | Apache-2.0 OR MIT | https://github.com/odilia-app/atspi |
| atspi-proxies | v0.13.0 | Apache-2.0 OR MIT | https://github.com/odilia-app/atspi |
| base64 | v0.22.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 |
| base64 | v0.23.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 |
| bitflags | v1.3.2 | MIT/Apache-2.0 | https://github.com/bitflags/bitflags |
| bitflags | v2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags |
| blocking | v1.7.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/blocking |
| by_address | v1.2.1 | MIT OR Apache-2.0 | https://github.com/mbrubeck/by_address |
| bytemuck | v1.25.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| bytemuck_derive | v1.12.1 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| byteorder | v1.5.0 | Unlicense OR MIT | https://github.com/BurntSushi/byteorder |
| byteorder-lite | v0.1.0 | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite |
| calloop | v0.13.0 | MIT | https://github.com/Smithay/calloop |
| calloop | v0.14.5 | MIT | https://github.com/Smithay/calloop |
| calloop-wayland-source | v0.3.0 | MIT | https://github.com/smithay/calloop-wayland-source |
| calloop-wayland-source | v0.4.1 | MIT | https://github.com/smithay/calloop-wayland-source |
| cfg-if | v1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| chrono | v0.4.45 | MIT OR Apache-2.0 | https://github.com/chronotope/chrono |
| chunked_transfer | v1.5.0 | MIT OR Apache-2.0 | https://github.com/frewsxcv/rust-chunked-transfer |
| clru | v0.6.3 | MIT | https://github.com/marmeladema/clru-rs |
| color_quant | v1.1.0 | MIT | https://github.com/image-rs/color_quant.git |
| colorchoice | v1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| concurrent-queue | v2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/concurrent-queue |
| const-field-offset | v0.2.1 | MIT OR Apache-2.0 | https://github.com/slint-ui/slint |
| const-field-offset-macro | v0.2.1 | MIT OR Apache-2.0 | https://github.com/slint-ui/slint |
| convert_case | v0.10.0 | MIT | https://github.com/rutrum/convert-case |
| core_detect | v1.0.0 | MIT/Apache-2.0 | https://github.com/thomcc/core_detect |
| countme | v3.0.1 | MIT OR Apache-2.0 | https://github.com/matklad/countme |
| crc32fast | v1.5.5 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| critical-section | v1.2.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/critical-section |
| crossbeam-channel | v0.5.17 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-deque | v0.8.8 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-epoch | v0.9.21 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-queue | v0.3.14 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-utils | v0.8.23 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| ctor | v0.10.1 | Apache-2.0 OR MIT | https://github.com/mmastrac/rust-ctor |
| cursor-icon | v1.2.0 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/cursor-icon |
| dasp_frame | v0.11.0 | MIT OR Apache-2.0 | https://github.com/rustaudio/dasp.git |
| dasp_sample | v0.11.0 | MIT OR Apache-2.0 | https://github.com/rustaudio/sample.git |
| data-encoding | v2.11.1 | MIT | https://github.com/ia0/data-encoding |
| data-url | v0.3.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url |
| derive_more | v2.1.1 | MIT | https://github.com/JelteF/derive_more |
| derive_more-impl | v2.1.1 | MIT | https://github.com/JelteF/derive_more |
| directories | v6.0.0 | MIT OR Apache-2.0 | https://github.com/soc/directories-rs |
| dirs-sys | v0.5.0 | MIT OR Apache-2.0 | https://github.com/dirs-dev/dirs-sys-rs |
| displaydoc | v0.2.7 | MIT OR Apache-2.0 | https://github.com/yaahc/displaydoc |
| dlib | v0.5.3 | MIT | https://github.com/elinorbgr/dlib |
| downcast-rs | v1.2.1 | MIT/Apache-2.0 | https://github.com/marcianx/downcast-rs |
| dpi | v0.1.2 | Apache-2.0 AND MIT | https://github.com/rust-windowing/winit |
| ebur128 | v0.1.11 | MIT | https://github.com/sdroege/ebur128 |
| either | v1.19.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/either |
| encoding_rs | v0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | https://github.com/hsivonen/encoding_rs |
| endi | v1.1.1 | MIT | https://github.com/zeenix/endi |
| enumflags2 | v0.7.12 | MIT OR Apache-2.0 | https://github.com/meithecatte/enumflags2 |
| enumflags2_derive | v0.7.12 | MIT OR Apache-2.0 | https://github.com/meithecatte/enumflags2 |
| env_filter | v2.0.0 | MIT OR Apache-2.0 | https://github.com/rust-cli/env_logger |
| env_logger | v0.11.11 | MIT OR Apache-2.0 | https://github.com/rust-cli/env_logger |
| equivalent | v1.0.3 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| errno | v0.3.15 | MIT OR Apache-2.0 | https://github.com/lambda-fairy/rust-errno |
| euclid | v0.22.14 | MIT OR Apache-2.0 | https://github.com/servo/euclid |
| event-listener | v5.4.2 | Apache-2.0 OR MIT | https://github.com/smol-rs/event-listener |
| event-listener-strategy | v0.5.4 | Apache-2.0 OR MIT | https://github.com/smol-rs/event-listener-strategy |
| extended | v0.1.0 | MIT | https://github.com/depp/extended-rs |
| fallible-iterator | v0.3.0 | MIT/Apache-2.0 | https://github.com/sfackler/rust-fallible-iterator |
| fallible-streaming-iterator | v0.1.9 | MIT/Apache-2.0 | https://github.com/sfackler/fallible-streaming-iterator |
| fastrand | v2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/fastrand |
| fdeflate | v0.3.7 | MIT OR Apache-2.0 | https://github.com/image-rs/fdeflate |
| femtovg | v0.28.0 | MIT OR Apache-2.0 | https://github.com/femtovg/femtovg |
| field-offset | v0.3.6 | MIT OR Apache-2.0 | https://github.com/Diggsey/rust-field-offset |
| fixed_decimal | v0.7.3 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| flate2 | v1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| float-cmp | v0.9.0 | MIT | https://github.com/mikedilger/float-cmp |
| fnv | v1.0.7 | Apache-2.0 / MIT | https://github.com/servo/rust-fnv |
| foldhash | v0.2.0 | Zlib | https://github.com/orlp/foldhash |
| font-types | v0.12.7 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| fontdb | v0.24.0 | MIT | https://github.com/RazrFalcon/fontdb |
| fontique | v0.12.0 | Apache-2.0 OR MIT | https://github.com/linebender/parley |
| form_urlencoded | v1.2.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url |
| futures | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-channel | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-core | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-executor | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-io | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-lite | v2.6.1 | Apache-2.0 OR MIT | https://github.com/smol-rs/futures-lite |
| futures-macro | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-sink | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-task | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-util | v0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| gethostname | v1.1.0 | Apache-2.0 | https://codeberg.org/swsnr/gethostname.rs.git |
| getrandom | v0.2.17 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| getrandom | v0.3.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| gif | v0.14.2 | MIT OR Apache-2.0 | https://github.com/image-rs/image-gif |
| glow | v0.18.0 | MIT OR Apache-2.0 OR Zlib | https://github.com/grovesNL/glow |
| glutin | v0.32.3 | Apache-2.0 | https://github.com/rust-windowing/glutin |
| glutin-winit | v0.5.0 | MIT | https://github.com/rust-windowing/glutin |
| glutin_egl_sys | v0.7.1 | Apache-2.0 | https://github.com/rust-windowing/glutin |
| glutin_glx_sys | v0.6.1 | Apache-2.0 | https://github.com/rust-windowing/glutin |
| harfrust | v0.12.0 | MIT | https://github.com/harfbuzz/harfrust |
| hashbrown | v0.14.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hashbrown | v0.16.1 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hashbrown | v0.17.1 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hashlink | v0.9.1 | MIT OR Apache-2.0 | https://github.com/kyren/hashlink |
| heck | v0.5.0 | MIT OR Apache-2.0 | https://github.com/withoutboats/heck |
| hex | v0.4.3 | MIT OR Apache-2.0 | https://github.com/KokaKiwi/rust-hex |
| htmlparser | v0.2.1 | MIT OR Apache-2.0 | https://github.com/jdrouet/htmlparser.git |
| httpdate | v1.0.3 | MIT OR Apache-2.0 | https://github.com/pyfisch/httpdate |
| i-slint-backend-selector | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| i-slint-backend-winit | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| i-slint-common | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| i-slint-compiler | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| i-slint-core | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| i-slint-core-macros | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| i-slint-renderer-femtovg | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| i-slint-renderer-software | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| iana-time-zone | v0.1.65 | MIT OR Apache-2.0 | https://github.com/strawlab/iana-time-zone |
| icu_collections | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_decimal | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_decimal_data | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_locale_core | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_locale_fallback | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_locale_fallback_data | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_normalizer | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_normalizer_data | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_properties | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_properties_data | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_provider | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_segmenter | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_segmenter_data | v2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| idna | v1.1.0 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ |
| idna_adapter | v1.2.2 | Apache-2.0 OR MIT | https://github.com/hsivonen/idna_adapter |
| if-addrs | v0.13.4 | MIT OR BSD-3-Clause | https://github.com/messense/if-addrs |
| image | v0.25.10 | MIT OR Apache-2.0 | https://github.com/image-rs/image |
| image-webp | v0.2.4 | MIT OR Apache-2.0 | https://github.com/image-rs/image-webp |
| imagesize | v0.15.0 | MIT | https://github.com/Roughsketch/imagesize |
| imgref | v1.12.3 | CC0-1.0 OR Apache-2.0 | https://github.com/kornelski/imgref |
| indexmap | v2.14.2 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| is_terminal_polyfill | v1.70.2 | MIT OR Apache-2.0 | https://github.com/polyfill-rs/is_terminal_polyfill |
| itertools | v0.15.0 | MIT OR Apache-2.0 | https://github.com/rust-itertools/itertools |
| itoa | v1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa |
| jiff | v0.2.46 | Unlicense OR MIT | https://github.com/BurntSushi/jiff |
| jiff-core | v0.1.8 | Unlicense OR MIT | https://github.com/BurntSushi/jiff |
| ksni | v0.3.7 | Unlicense | https://github.com/iovxw/ksni |
| kurbo | v0.13.1 | Apache-2.0 OR MIT | https://github.com/linebender/kurbo |
| lazy_static | v1.5.1 | MIT OR Apache-2.0 | https://github.com/rust-lang-nursery/lazy-static.rs |
| libc | v0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| libloading | v0.8.9 | ISC | https://github.com/nagisa/rust_libloading/ |
| libm | v0.2.16 | MIT | https://github.com/rust-lang/compiler-builtins |
| libsqlite3-sys | v0.30.1 | MIT | https://github.com/rusqlite/rusqlite |
| linebender_resource_handle | v0.1.1 | Apache-2.0 OR MIT | https://github.com/linebender/raw_resource_handle |
| linux-raw-sys | v0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| linux-raw-sys | v0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| litemap | v0.8.3 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| lock_api | v0.4.14 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| lofty | v0.22.4 | MIT OR Apache-2.0 | https://github.com/Serial-ATA/lofty-rs |
| lofty_attr | v0.11.1 | MIT OR Apache-2.0 | https://github.com/Serial-ATA/lofty-rs |
| log | v0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log |
| lyon_algorithms | v1.0.22 | MIT OR Apache-2.0 | https://github.com/nical/lyon |
| lyon_extra | v1.1.0 | MIT OR Apache-2.0 | https://github.com/nical/lyon |
| lyon_geom | v1.0.20 | MIT OR Apache-2.0 | https://github.com/nical/lyon |
| lyon_path | v1.0.19 | MIT OR Apache-2.0 | https://github.com/nical/lyon |
| memchr | v2.8.3 | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| memmap2 | v0.9.12 | MIT OR Apache-2.0 | https://github.com/RazrFalcon/memmap2-rs |
| memoffset | v0.9.1 | MIT | https://github.com/Gilnaa/memoffset |
| miniz_oxide | v0.8.9 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| miniz_oxide | v0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| moxcms | v0.8.1 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git |
| multiversion_no_op | v1.0.0 | Apache-2.0 OR MIT | https://github.com/hsivonen/multiversion_no_op |
| natord | v1.0.9 | MIT | https://github.com/lifthrasiir/rust-natord |
| num-complex | v0.4.6 | MIT OR Apache-2.0 | https://github.com/rust-num/num-complex |
| num-integer | v0.1.47 | MIT OR Apache-2.0 | https://github.com/rust-num/num-integer |
| num-traits | v0.2.19 | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits |
| num_enum | v0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | https://github.com/illicitonion/num_enum |
| num_enum_derive | v0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | https://github.com/illicitonion/num_enum |
| ogg_pager | v0.7.2 | MIT OR Apache-2.0 | https://github.com/Serial-ATA/lofty-rs |
| once_cell | v1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| option-ext | v0.2.0 | MPL-2.0 | https://github.com/soc/option-ext.git |
| ordered-stream | v0.2.0 | MIT OR Apache-2.0 | https://github.com/danieldg/ordered-stream |
| owned_ttf_parser | v0.25.1 | Apache-2.0 | https://github.com/alexheretic/owned-ttf-parser |
| parking | v2.2.1 | Apache-2.0 OR MIT | https://github.com/smol-rs/parking |
| parking_lot | v0.12.5 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| parking_lot_core | v0.9.12 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| parlance | v0.1.1 | Apache-2.0 OR MIT | https://github.com/linebender/parley |
| parley | v0.12.0 | Apache-2.0 OR MIT | https://github.com/linebender/parley |
| parley_data | v0.12.0 | Apache-2.0 OR MIT | https://github.com/linebender/parley |
| parley_emoji | v0.12.0 | MIT | https://github.com/linebender/parley |
| parley_engine | v0.12.0 | Apache-2.0 OR MIT | https://github.com/linebender/parley |
| paste | v1.0.15 | MIT OR Apache-2.0 | https://github.com/dtolnay/paste |
| pastey | v0.2.3 | MIT OR Apache-2.0 | https://github.com/as1100k/pastey |
| percent-encoding | v2.3.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ |
| phf | v0.14.0 | MIT | https://github.com/rust-phf/rust-phf |
| phf_generator | v0.14.0 | MIT | https://github.com/rust-phf/rust-phf |
| phf_macros | v0.14.0 | MIT | https://github.com/rust-phf/rust-phf |
| phf_shared | v0.14.0 | MIT | https://github.com/rust-phf/rust-phf |
| pico-args | v0.5.0 | MIT | https://github.com/RazrFalcon/pico-args |
| pin-project | v1.2.0 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project |
| pin-project-internal | v1.2.0 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project |
| pin-project-lite | v0.2.18 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite |
| pin-utils | v0.1.1 | MIT OR Apache-2.0 | https://github.com/rust-lang/pin-utils |
| pin-weak | v1.1.0 | MIT | https://github.com/sixtyfpsui/pin-weak |
| piper | v0.2.5 | MIT OR Apache-2.0 | https://github.com/smol-rs/piper |
| png | v0.18.1 | MIT OR Apache-2.0 | https://github.com/image-rs/image-png |
| polling | v3.11.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/polling |
| pollster | v0.4.0 | Apache-2.0/MIT | https://github.com/zesterer/pollster |
| polycool | v0.4.0 | MIT OR Apache-2.0 | https://github.com/linebender/kurbo |
| portable-atomic | v1.15.0 | Apache-2.0 OR MIT | https://github.com/taiki-e/portable-atomic |
| potential_utf | v0.1.6 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| ppv-lite86 | v0.2.21 | MIT OR Apache-2.0 | https://github.com/cryptocorrosion/cryptocorrosion |
| primal-check | v0.3.4 | MIT OR Apache-2.0 | https://github.com/huonw/primal |
| proc-macro-crate | v3.5.0 | MIT OR Apache-2.0 | https://github.com/bkchr/proc-macro-crate |
| proc-macro2 | v1.0.107 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| pulldown-cmark | v0.13.6 | MIT | https://github.com/raphlinus/pulldown-cmark |
| pxfm | v0.1.30 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm |
| quick-error | v2.0.1 | MIT/Apache-2.0 | http://github.com/tailhook/quick-error |
| quick-xml | v0.37.5 | MIT | https://github.com/tafia/quick-xml |
| quick-xml | v0.41.0 | MIT | https://github.com/tafia/quick-xml |
| quote | v1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| rand | v0.8.8 | MIT OR Apache-2.0 | https://github.com/rust-random/rand |
| rand | v0.9.5 | MIT OR Apache-2.0 | https://github.com/rust-random/rand |
| rand_chacha | v0.3.1 | MIT OR Apache-2.0 | https://github.com/rust-random/rand |
| rand_chacha | v0.9.0 | MIT OR Apache-2.0 | https://github.com/rust-random/rand |
| rand_core | v0.6.4 | MIT OR Apache-2.0 | https://github.com/rust-random/rand |
| rand_core | v0.9.5 | MIT OR Apache-2.0 | https://github.com/rust-random/rand |
| raw-window-handle | v0.6.2 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/raw-window-handle |
| rayon | v1.12.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/rayon |
| rayon-core | v1.13.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/rayon |
| read-fonts | v0.41.0 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| realfft | v3.5.1 | MIT | https://github.com/HEnquist/realfft |
| regex | v1.13.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| regex-automata | v0.4.19 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| regex-syntax | v0.8.12 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| resvg | v0.49.0 | Apache-2.0 OR MIT | https://github.com/linebender/resvg |
| rfd | v0.15.4 | MIT | https://github.com/PolyMeilex/rfd |
| rgb | v0.8.53 | MIT | https://github.com/kornelski/rust-rgb |
| ring | v0.17.14 | Apache-2.0 AND ISC | https://github.com/briansmith/ring |
| rowan | v0.17.0 | MIT OR Apache-2.0 | https://github.com/rust-analyzer/rowan |
| roxmltree | v0.21.2 | MIT OR Apache-2.0 | https://github.com/RazrFalcon/roxmltree |
| rspolib | v0.1.2 | MIT | https://github.com/mondeja/rspolib |
| rtrb | v0.3.6 | MIT OR Apache-2.0 | https://github.com/mgeier/rtrb |
| rubato | v0.15.0 | MIT | https://github.com/HEnquist/rubato |
| rusqlite | v0.32.1 | MIT | https://github.com/rusqlite/rusqlite |
| rustc-hash | v1.1.0 | Apache-2.0/MIT | https://github.com/rust-lang-nursery/rustc-hash |
| rustfft | v6.4.1 | MIT OR Apache-2.0 | https://github.com/ejmahler/RustFFT |
| rustix | v0.38.44 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| rustix | v1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| rustls | v0.23.46 | Apache-2.0 OR ISC OR MIT | https://github.com/rustls/rustls |
| rustls-pki-types | v1.16.0 | MIT OR Apache-2.0 | https://github.com/rustls/pki-types |
| rustls-webpki | v0.103.17 | ISC | https://github.com/rustls/webpki |
| rustversion | v1.0.23 | MIT OR Apache-2.0 | https://github.com/dtolnay/rustversion |
| same-file | v1.0.6 | Unlicense/MIT | https://github.com/BurntSushi/same-file |
| scoped-tls | v1.0.1 | MIT/Apache-2.0 | https://github.com/alexcrichton/scoped-tls |
| scoped-tls-hkt | v0.1.5 | MIT/Apache-2.0 | https://github.com/Diggsey/scoped-tls-hkt |
| scopeguard | v1.2.0 | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard |
| sctk-adwaita | v0.10.1 | MIT | https://github.com/PolyMeilex/sctk-adwaita |
| serde | v1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_core | v1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_derive | v1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_json | v1.0.154 | MIT OR Apache-2.0 | https://github.com/serde-rs/json |
| serde_repr | v0.1.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/serde-repr |
| serde_spanned | v0.6.9 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| signal-hook-registry | v1.4.8 | MIT OR Apache-2.0 | https://github.com/vorner/signal-hook |
| simd-adler32 | v0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 |
| simdutf8 | v0.1.5 | MIT OR Apache-2.0 | https://github.com/rusticstuff/simdutf8 |
| simplecss | v0.2.2 | Apache-2.0 OR MIT | https://github.com/linebender/simplecss |
| siphasher | v1.0.4 | MIT OR Apache-2.0 | https://github.com/jedisct1/rust-siphash |
| skrifa | v0.44.0 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| slab | v0.4.12 | MIT | https://github.com/tokio-rs/slab |
| slint | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| slint-macros | v1.19.0 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | https://github.com/slint-ui/slint |
| slotmap | v1.1.1 | Zlib | https://github.com/orlp/slotmap |
| smallvec | v1.16.6 | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec |
| smithay-client-toolkit | v0.19.2 | MIT | https://github.com/smithay/client-toolkit |
| smithay-client-toolkit | v0.20.0 | MIT | https://github.com/smithay/client-toolkit |
| smithay-clipboard | v0.7.3 | MIT | https://github.com/smithay/smithay-clipboard |
| smol_str | v0.2.2 | MIT OR Apache-2.0 | https://github.com/rust-analyzer/smol_str |
| smol_str | v0.3.7 | MIT OR Apache-2.0 | https://github.com/rust-lang/rust-analyzer/tree/master/lib/smol_str |
| snafu | v0.8.9 | MIT OR Apache-2.0 | https://github.com/shepmaster/snafu |
| snafu-derive | v0.8.9 | MIT OR Apache-2.0 | https://github.com/shepmaster/snafu |
| socket2 | v0.5.10 | MIT OR Apache-2.0 | https://github.com/rust-lang/socket2 |
| softbuffer | v0.4.8 | MIT OR Apache-2.0 | https://github.com/rust-windowing/softbuffer |
| spin_on | v0.1.1 | Apache-2.0 OR MIT |  |
| stable_deref_trait | v1.2.1 | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait |
| static_assertions | v1.1.0 | MIT OR Apache-2.0 | https://github.com/nvzqz/static-assertions-rs |
| strength_reduce | v0.2.4 | MIT OR Apache-2.0 | http://github.com/ejmahler/strength_reduce |
| strict-num | v0.1.1 | MIT | https://github.com/RazrFalcon/strict-num |
| strum | v0.28.0 | MIT | https://github.com/Peternator7/strum |
| strum_macros | v0.28.0 | MIT | https://github.com/Peternator7/strum |
| subtle | v2.6.1 | BSD-3-Clause | https://github.com/dalek-cryptography/subtle |
| svgtypes | v0.16.2 | Apache-2.0 OR MIT | https://github.com/linebender/svgtypes |
| swash | v0.2.10 | Apache-2.0 OR MIT | https://github.com/dfrg/swash |
| symphonia | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-bundle-flac | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-bundle-mp3 | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-codec-aac | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-codec-adpcm | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-codec-alac | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-codec-pcm | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-codec-vorbis | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-core | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-format-caf | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-format-isomp4 | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-format-mkv | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-format-ogg | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-format-riff | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-metadata | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| symphonia-utils-xiph | v0.5.5 | MPL-2.0 | https://github.com/pdeljanov/Symphonia |
| syn | v2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| syn | v3.0.10 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| synstructure | v0.14.0 | MIT | https://github.com/mystor/synstructure |
| sys-locale | v0.3.2 | MIT OR Apache-2.0 | https://github.com/1Password/sys-locale |
| taffy | v0.15.1 | MIT | https://github.com/DioxusLabs/taffy |
| task-local | v0.1.1 | MIT OR Apache-2.0 | https://github.com/BugenZhao/task-local |
| text-size | v1.1.1 | MIT OR Apache-2.0 | https://github.com/rust-analyzer/text-size |
| thiserror | v1.0.69 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror | v2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror-impl | v1.0.69 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror-impl | v2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| tiny-skia | v0.11.4 | BSD-3-Clause | https://github.com/RazrFalcon/tiny-skia |
| tiny-skia | v0.12.0 | BSD-3-Clause | https://github.com/linebender/tiny-skia |
| tiny-skia-path | v0.11.4 | BSD-3-Clause | https://github.com/RazrFalcon/tiny-skia/tree/master/path |
| tiny-skia-path | v0.12.0 | BSD-3-Clause | https://github.com/linebender/tiny-skia/tree/master/path |
| tiny-xlib | v0.2.5 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/tiny-xlib |
| tiny_http | v0.12.0 | MIT OR Apache-2.0 | https://github.com/tiny-http/tiny-http |
| tinystr | v0.8.5 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| tinyvec | v1.13.3 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/tinyvec |
| toml | v0.8.23 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_datetime | v0.6.11 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_datetime | v1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_edit | v0.22.27 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_edit | v0.25.19+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_parser | v1.1.5+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_write | v0.1.2 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_writer | v1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| tracing | v0.1.44 | MIT | https://github.com/tokio-rs/tracing |
| tracing-attributes | v0.1.31 | MIT | https://github.com/tokio-rs/tracing |
| tracing-core | v0.1.36 | MIT | https://github.com/tokio-rs/tracing |
| transpose | v0.2.3 | MIT OR Apache-2.0 | https://github.com/ejmahler/transpose |
| ttf-parser | v0.25.1 | MIT OR Apache-2.0 | https://github.com/harfbuzz/ttf-parser |
| typed-index-collections | v3.5.0 | MIT OR Apache-2.0 | https://github.com/zheland/typed-index-collections |
| unicase | v2.10.0 | MIT OR Apache-2.0 | https://github.com/seanmonstar/unicase |
| unicode-bidi | v0.3.18 | MIT OR Apache-2.0 | https://github.com/servo/unicode-bidi |
| unicode-ident | v1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| unicode-linebreak | v0.1.5 | Apache-2.0 | https://github.com/axelf4/unicode-linebreak |
| unicode-script | v0.5.9 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-script |
| unicode-segmentation | v1.13.3 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation |
| unicode-vo | v0.1.0 | MIT/Apache-2.0 | https://github.com/RazrFalcon/unicode-vo |
| unicode-width | v0.2.3 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-width |
| unicode-xid | v0.2.6 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-xid |
| untrusted | v0.9.0 | ISC | https://github.com/briansmith/untrusted |
| ureq | v2.12.1 | MIT OR Apache-2.0 | https://github.com/algesten/ureq |
| url | v2.5.8 | MIT OR Apache-2.0 | https://github.com/servo/rust-url |
| urlencoding | v2.1.3 | MIT | https://github.com/kornelski/rust_urlencoding |
| usvg | v0.49.0 | Apache-2.0 OR MIT | https://github.com/linebender/resvg |
| utf8_iter | v1.1.0 | Apache-2.0 OR MIT | https://github.com/hsivonen/utf8_iter |
| utf8parse | v0.2.2 | Apache-2.0 OR MIT | https://github.com/alacritty/vte |
| utf_types | v1.0.0 | Apache-2.0 OR MIT | https://github.com/hsivonen/utf_types |
| uuid | v1.29.3 | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid |
| vtable | v0.5.1 | MIT OR Apache-2.0 | https://github.com/slint-ui/slint |
| vtable-macro | v0.5.1 | MIT OR Apache-2.0 | https://github.com/slint-ui/slint |
| walkdir | v2.5.0 | Unlicense/MIT | https://github.com/BurntSushi/walkdir |
| wayland-backend | v0.3.17 | MIT | https://github.com/smithay/wayland-rs |
| wayland-client | v0.31.15 | MIT | https://github.com/smithay/wayland-rs |
| wayland-csd-frame | v0.3.0 | MIT | https://github.com/rust-windowing/wayland-csd-frame |
| wayland-cursor | v0.31.14 | MIT | https://github.com/smithay/wayland-rs |
| wayland-protocols | v0.32.13 | MIT | https://github.com/smithay/wayland-rs |
| wayland-protocols-experimental | v20250721.0.1 | MIT | https://github.com/smithay/wayland-rs |
| wayland-protocols-misc | v0.3.12 | MIT | https://github.com/smithay/wayland-rs |
| wayland-protocols-plasma | v0.3.12 | MIT | https://github.com/smithay/wayland-rs |
| wayland-protocols-wlr | v0.3.12 | MIT | https://github.com/smithay/wayland-rs |
| wayland-scanner | v0.31.11 | MIT | https://github.com/smithay/wayland-rs |
| wayland-sys | v0.31.11 | MIT | https://github.com/smithay/wayland-rs |
| webbrowser | v1.2.7 | MIT OR Apache-2.0 | https://github.com/amodm/webbrowser-rs |
| webpki-roots | v0.26.11 | CDLA-Permissive-2.0 | https://github.com/rustls/webpki-roots |
| webpki-roots | v1.0.12 | CDLA-Permissive-2.0 | https://github.com/rustls/webpki-roots |
| weezl | v0.1.12 | MIT OR Apache-2.0 | https://github.com/image-rs/weezl |
| winit | v0.30.13 | Apache-2.0 | https://github.com/rust-windowing/winit |
| winnow | v0.7.15 | MIT | https://github.com/winnow-rs/winnow |
| winnow | v1.0.5 | MIT | https://github.com/winnow-rs/winnow |
| writeable | v0.6.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| x11-dl | v2.21.0 | MIT | https://github.com/AltF02/x11-rs.git |
| x11rb | v0.13.2 | MIT OR Apache-2.0 | https://github.com/psychon/x11rb |
| x11rb-protocol | v0.13.2 | MIT OR Apache-2.0 | https://github.com/psychon/x11rb |
| xcursor | v0.3.11 | MIT | https://github.com/esposm03/xcursor-rs |
| xkbcommon-dl | v0.4.2 | MIT | https://github.com/rust-windowing/xkbcommon-dl |
| xkeysym | v0.2.1 | MIT OR Apache-2.0 OR Zlib | https://github.com/notgull/xkeysym |
| xmlwriter | v0.1.0 | MIT | https://github.com/RazrFalcon/xmlwriter |
| yazi | v0.2.2 | Apache-2.0 OR MIT | https://github.com/dfrg/yazi |
| yeslogic-fontconfig-sys | v6.0.1 | MIT | https://github.com/yeslogic/fontconfig-rs |
| yoke | v0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| yoke-derive | v0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zbus | v5.19.0 | MIT | https://github.com/z-galaxy/zbus/ |
| zbus-lockstep | v0.5.2 | MIT | https://github.com/luukvanderduim/zbus-lockstep |
| zbus-lockstep-macros | v0.5.2 | MIT | https://github.com/luukvanderduim/zbus-lockstep |
| zbus_macros | v5.19.0 | MIT | https://github.com/z-galaxy/zbus/ |
| zbus_names | v4.3.5 | MIT | https://github.com/z-galaxy/zbus/ |
| zbus_xml | v5.2.1 | MIT | https://github.com/z-galaxy/zbus/ |
| zcheapstr | v1.3.0 | MIT | https://github.com/z-galaxy/zcheapstr/ |
| zeno | v0.3.3 | Apache-2.0 OR MIT | https://github.com/dfrg/zeno |
| zerocopy | v0.8.63 | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy |
| zerofrom | v0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerofrom-derive | v0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zeroize | v1.9.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| zerotrie | v0.2.5 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerovec | v0.11.9 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerovec-derive | v0.11.7 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zmij | v1.0.23 | MIT | https://github.com/dtolnay/zmij |
| zune-core | v0.5.3 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image |
| zune-jpeg | v0.5.15 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg |
| zvariant | v5.15.1 | MIT | https://github.com/z-galaxy/zbus/ |
| zvariant_derive | v5.15.1 | MIT | https://github.com/z-galaxy/zbus/ |
| zvariant_utils | v4.2.0 | MIT | https://github.com/z-galaxy/zbus/ |
