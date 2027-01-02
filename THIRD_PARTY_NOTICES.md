# Third-party notices

## Geist (SIL OFL 1.1)

The bundled Geist variable font used for the interface sans stack is copied
unmodified from Orca 1.4.214's `Geist-Variable.woff2` (`ui/src/assets/fonts/`).
Copyright (c) 2023 Vercel, in collaboration with basement.studio. Distributed
under the SIL Open Font License, Version 1.1; the full license text is kept at
`ui/src/assets/fonts/Geist-OFL.txt`. Each bundled app also ships the same
font and license in its `app/ui/` directory. Source: <https://github.com/vercel/geist-font>.

```text
Copyright (c) 2023 Vercel, in collaboration with basement.studio

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL

-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply to any
document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to
a new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION AND CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name
as presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created using
the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```

## DeepSeek Harness Computer Use (MIT)

Desktop control runs the pinned DeepSeek Harness `cua-mcp` profile and its
platform providers (`@deepseek-ai/dsh-cua-mcp` and CUA dependencies,
upstream commit `361c7c02f1cd`, version `0.4.1-alpha.2`). The upstream MIT
license and third-party notices are shipped in
`cua-runtime/licenses/deepseek-harness-LICENSE.txt` and
`cua-runtime/licenses/THIRD_PARTY_NOTICES.md`, with sources under
`vendor/deepseek-cua/`.

The legacy desktop driver binary and its downloader are no longer bundled
or fetched.

## Android client dependencies

`android/` uses Jetpack Compose, AndroidX Security Crypto, OkHttp, Gson,
Markwon (Apache-2.0), AndroidSVG (Apache-2.0), AndroidX Media3 ExoPlayer
and Media3 HLS (Apache-2.0) and PDFBox-Android (Apache-2.0). Their upstream licenses apply;
no Google/Firebase private configuration or service-account key is bundled.

On-device phone OCR uses the bundled Google ML Kit text-recognition Chinese
model (`com.google.mlkit:text-recognition-chinese:16.0.1`, with its Google
Play services tasks/vision transitive dependencies). ML Kit is proprietary
and governed by the Google ML Kit Terms of Service
(https://developers.google.com/ml-kit/terms), not an open-source license. It
runs offline in the app, only after the phone holder separately enables
on-device text recognition for a timed grant, and does not upload frames or
call a Google service. Gradle metadata in the Android build records the
resolved versions and checksums.

Optional Android background-screen channels use the Apache-2.0 Shizuku API
(`dev.rikka.shizuku:api` / `provider`, https://github.com/RikkaApps/Shizuku)
and, for local wireless debugging, Apache-2.0 `okhttp-tls`
(https://github.com/square/okhttp) plus Apache-2.0 `spake2-boringssl`
(https://github.com/dinbtechit/spake2-boringssl) to run the AOSP TLS 1.3 +
SPAKE2 pairing protocol and a TLS-wrapped ADB shell. Neither channel is
required for main-screen phone control. Pairing codes stay in RAM and are
never written to logs or disk.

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

## ONNX Runtime (MIT)

The host links [ONNX Runtime](https://github.com/microsoft/onnxruntime) via
the Rust `ort` crate (CPU everywhere; CoreML Neural Engine on Apple; shared
library `onnxruntime.dll` / `libonnxruntime.dylib` / `libonnxruntime.so`
staged beside `xgrass-harness`). ONNX Runtime is MIT-licensed (Copyright (c)
Microsoft Corporation). No CUDA or DirectML execution provider is bundled.

## SenseVoice (MIT)

SenseVoice Small ONNX weights (`iic/SenseVoiceSmall-onnx` on ModelScope) are
**not** shipped. Users download them through the Local Models app. The
upstream SenseVoice project is MIT-licensed
(<https://github.com/FunAudioLLM/SenseVoice>). The host only runs a graph the
user already stored under the Local Models data directory.
