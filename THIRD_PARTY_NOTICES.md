# Third-party notices

## Cua Driver (MIT)

The desktop-control sidecar is an unmodified build of
[trycua/cua](https://github.com/trycua/cua)'s `cua-driver-rs` release,
pinned to `v0.73.7`. It is MIT licensed; the upstream `LICENSE` applies.

Only the MIT-licensed driver is bundled. The separate `cua-perception`
extension is **not** included: its OmniParser component is AGPL-3.0-only.

## Android client dependencies

`android/` uses Jetpack Compose, AndroidX Security Crypto, OkHttp, Gson,
Markwon (Apache-2.0), AndroidSVG (Apache-2.0), AndroidX Media3 ExoPlayer
(Apache-2.0) and PDFBox-Android (Apache-2.0). Their upstream licenses apply;
no Google/Firebase private configuration or service-account key is bundled.

## DeepSeek Harness (MIT)

Browser/CUA policy, ownership rules and tool-result shaping were informed by
`D:/Projects/deepseek-harness` (MIT, Copyright 2026 DeepSeek). No Cordis plugin
system, marketplace or `cua_run_code` REPL was copied.

## UI UX Pro Max skill (MIT)

The built-in `ui-ux-pro-max` skill under `built-in-skills/ui-ux-pro-max/` is a
vendored copy of [nextlevelbuilder/ui-ux-pro-max-skill](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill)
(MIT, Copyright 2024 Next Level Builder), pinned to commit
`6232af2d96dd32274d7fbbac67c3ae3f3fffc71d`. The upstream `LICENSE` is kept
beside the skill. `scripts/tests` is omitted; `xgrass.md` is an xgrass-specific
overlay and is not part of upstream.

## Logo Design skill (MIT, with trademark notice)

The built-in `logo-design` skill under `built-in-skills/logo-design/` is a
vendored copy of the upstream "lite" layout of `skills/logo-design` (without
`assets/library/svg/` and `gallery.html`; no files are edited) from
[kaankiziltug/logo-design-skill](https://github.com/kaankiziltug/logo-design-skill)
(MIT, Copyright (c) 2026 kaankiziltug), pinned to commit
`9e92d677c1c4b971c13f492d62d81a3de7d27442`. The upstream `LICENSE` and
`TRADEMARKS.md` are kept beside the skill. The MIT license covers the skill text,
scripts, templates and catalog data only. The 1,400+ third-party logo SVG files
of the upstream library (`assets/library/svg/`) are trademarks of their
respective owners and are deliberately not bundled; the catalog metadata only
names those brands and describes their marks. xgrass-chat grants no rights to
any of these trademarks.

## xterm.js and addon-fit (MIT)

The built-in Terminal app vendors the unmodified `@xterm/xterm@5.5.0` and
`@xterm/addon-fit@0.10.0` browser bundles under
`built-in-apps/terminal/app/ui/vendor/` (MIT, Copyright 2014-2025 The xterm.js
authors). Their upstream license files are kept beside the vendored files.

## OpenHowNet HowNet core data (MIT)

`xgrass-harness` embeds a compressed, filtered copy of the OpenHowNet core
HowNet dictionary (`HowNet.txt`, 237,974 entries) for offline Chinese and
English synonym expansion. Source archive:
`https://thunlp.oss-cn-qingdao.aliyuncs.com/OpenHowNet/HowNet.zip` (download
page `https://openhownet.thunlp.org/download`, retrieved 2026-12-24,
`HowNet.zip` SHA-256
`28e5abf27d430fa204314dee0fa3d4275db1bf84433acc984dc3bb3e6d8df4fb`,
`HowNet.txt` SHA-256
`445a6d227e7a0cb5d8272b086cae53734047d85db2d5db98b7eb5b55aca16db6`).
The official download page presents this data under the "OpenHowNet Data Open
Source Usage Agreement (MIT)" with the following license text. Citation:
Fanchao Qi, Chenghao Yang, Zhiyuan Liu, Qiang Dong, Maosong Sun, Zhendong
Dong. 2019. OpenHowNet: An Open Sememe-based Lexical Knowledge Base.
arXiv:1901.09957. The unmodified license text is also shipped in
`crates/xgrass-core/assets/synonyms/licenses/OpenHowNet-MIT.txt` and can be
printed with `xgrass-harness licenses`.

```text
MIT License

Copyright (c) 2019 THUNLP

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Princeton WordNet 3.0 (WordNet 3.0 License)

`xgrass-harness` embeds a compressed, filtered copy of the Princeton WordNet
3.0 `dict/data.noun`, `data.verb`, `data.adj` and `data.adv` files for offline
English synonym expansion. Source archive:
`https://wordnetcode.princeton.edu/3.0/WordNet-3.0.tar.gz` (download page
`https://wordnet.princeton.edu/download/current-version`, retrieved
2026-12-24, `WordNet-3.0.tar.gz` SHA-256
`640db279c949a88f61f851dd54ebbb22d003f8b90b85267042ef85a3781d3a52`).
The unmodified license text is also shipped in
`crates/xgrass-core/assets/synonyms/licenses/WordNet-3.0-LICENSE.txt` and can
be printed with `xgrass-harness licenses`.

```text
WordNet Release 3.0

This software and database is being provided to you, the LICENSEE, by  
Princeton University under the following license.  By obtaining, using  
and/or copying this software and database, you agree that you have  
read, understood, and will comply with these terms and conditions.:
  
Permission to use, copy, modify and distribute this software and  
database and its documentation for any purpose and without fee or  
royalty is hereby granted, provided that you agree to comply with  
the following copyright notice and statements, including the disclaimer,  
and that the same appear on ALL copies of the software, database and  
documentation, including modifications that you make for internal  
use or for distribution.
  
WordNet 3.0 Copyright 2006 by Princeton University.  All rights reserved.
  
THIS SOFTWARE AND DATABASE IS PROVIDED "AS IS" AND PRINCETON  
UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES, EXPRESS OR  
IMPLIED.  BY WAY OF EXAMPLE, BUT NOT LIMITATION, PRINCETON  
UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES OF MERCHANT-  
ABILITY OR FITNESS FOR ANY PARTICULAR PURPOSE OR THAT THE USE  
OF THE LICENSED SOFTWARE, DATABASE OR DOCUMENTATION WILL NOT  
INFRINGE ANY THIRD PARTY PATENTS, COPYRIGHTS, TRADEMARKS OR  
OTHER RIGHTS.
  
The name of Princeton University or Princeton may not be used in  
advertising or publicity pertaining to distribution of the software  
and/or database.  Title to copyright in this software, database and  
any associated documentation shall at all times remain with  
Princeton University and LICENSEE agrees to preserve same.
```
