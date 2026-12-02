# Catalogue and test data provenance

- `s57objectclasses.csv` and `s57attributes.csv` are copied unchanged from GDAL
  (`ogr/ogrsf_frmts/s57/data/`, master branch, 30 Nov 2026).
  `s57expectedinput.csv` (the meaning of each enumerated value) comes from
  the same folder on 2 Dec 2026, converted from Latin-1 to UTF-8.
- `s57supplement.csv` is Recdis's own: enumerated values that S-57
  supplements added after GDAL's table (CATREA 26 to 28, RESTRN 16 to 27),
  seen in current US cells. They transcribe
  the IHO S-57 Edition 3.1 object catalogue.
- `../tests/data/1B5X02NE.000` is GDAL's S-57 sample cell
  (`autotest/ogr/data/s57/1B5X02NE.000`), a small synthetic test cell.

GDAL is distributed under the MIT licence:

> Permission is hereby granted, free of charge, to any person obtaining a
> copy of this software and associated documentation files (the "Software"),
> to deal in the Software without restriction, including without limitation
> the rights to use, copy, modify, merge, publish, distribute, sublicense,
> and/or sell copies of the Software, and to permit persons to whom the
> Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included
> in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
> OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL
> THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
> FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
> DEALINGS IN THE SOFTWARE.
