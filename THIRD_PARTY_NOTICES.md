# Third-party notices

## Wakuwaku

Ciallo is an independently maintained derivative of [Wakuwaku](https://github.com/zhoupengjie/wakuwaku) by Pengjie Zhou. Copyright (c) 2026 Pengjie Zhou. See LICENSE-WAKUWAKU for the complete upstream MIT license and sprite exclusion.

## Regional data

The offline administrative hierarchy in assets/weather/regions.tsv was extracted from [ChinaGeoJson info.json](https://github.com/zhChuXiao/ChinaGeoJson/blob/master/info.json), copyright (c) 2024 ChuXiao. Only identifiers, parent codes, names and center coordinates are included. The MIT notice is in assets/weather/LICENSE.txt (Licenses/ChinaGeoJson.txt in a packaged build).

Glass Studio and the optional Ciallo liquid controls share a port of formulas and code from `bilalgursen/liquid-glass` at `ac2ce0d0e7ce112b0ca603da7d106497270e0b9a`. The shared physical models and optics acknowledge the upstream projects listed below. The notices include each upstream MIT license.

The native program uses the workspace Rust dependencies. The original Web UI SDK, Three.js, Lucide icons, and historical SVG displacement utility are outside the shipped Studio code.

## Liquid Glass UI

[Upstream source](https://github.com/bilalgursen/liquid-glass/tree/ac2ce0d0e7ce112b0ca603da7d106497270e0b9a)

MIT License

Copyright (c) 2026 Bilal Abdullah Gürşen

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

## Glisse

[Upstream source](https://github.com/0kzh/glisse/blob/e48f8d1481db2c347a898e1480d358168e4f9db6/LICENSE)

MIT License

Copyright (c) 2026 Kelvin Zhang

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

## Glass HQ Liquid Glass

[Upstream source](https://github.com/Glass-HQ/liquid-glass/blob/1c1ad32e1dfcb524f6fc47b2278d27194f3fd48b/LICENSE)

MIT License

Copyright (c) 2026 Glass HQ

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

## Liquid Glass Studio

[Upstream source](https://github.com/iyinchao/liquid-glass-studio/blob/36e8ef2e512886605c488ad760f1899b909b64ee/LICENSE)

MIT License

Copyright (c) 2024 Charles Yin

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

## Public build assets

- [Inter](https://github.com/google/fonts/tree/main/ofl/inter), [Noto Sans SC](https://github.com/google/fonts/tree/main/ofl/notosanssc), [JetBrains Mono](https://github.com/google/fonts/tree/main/ofl/jetbrainsmono) and the Noto Sans JP kana subset use the SIL Open Font License 1.1. See assets/fonts for the individual copyright and license notices.
- Weather data and geocoding are provided by [Open-Meteo](https://open-meteo.com/).
- Icon notices are in assets/icons/LICENSE-meteocons.txt and assets/icons/LICENSE-token-monitor.txt. Brand marks belong to their respective owners.
- See the THIRD_PARTY_NOTICES.txt files in builtin-plugins for the Bluetooth, quota and music readers. The Windows SMTC helper is a prebuilt third-party component under the MIT license in builtin-plugins/qqmusic-lyrics/reader/LICENSE.
- The Windows runtime is obtained separately from python.org by the build script. The Python license is provided in runtime/LICENSE.txt and the downloaded distribution.
