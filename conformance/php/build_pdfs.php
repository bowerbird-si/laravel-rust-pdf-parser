<?php

declare(strict_types=1);

/**
 * Deterministic generator for synthetic test PDFs used by the conformance suite.
 *
 * Every PDF is hand-assembled from minimal ISO 32000-1 objects (classic xref tables,
 * xref streams, PNG Up predictors, compressed object streams, fonts, ToUnicode CMaps,
 * Differences arrays, Form/Image XObjects, XMP packets, and malformed inputs).
 * Zero external or upstream files are used.
 */

/**
 * Assemble a classic PDF 1.4 document with an xref table and trailer.
 *
 * @param array<int, string> $objects      Map of object number => object body (without "N 0 obj" / "endobj")
 * @param array<string, string> $trailerExtra Additional trailer dictionary entries (e.g. 'Root' => '1 0 R')
 * @param string $header                   PDF header line (default "%PDF-1.4")
 * @param string $leadingBytes             Optional bytes prepended before the header
 * @param string $eol                      Line ending ("\n" or "\r\n")
 */
function buildClassicPdf(
    array $objects,
    array $trailerExtra = [],
    string $header = '%PDF-1.4',
    string $leadingBytes = '',
    string $eol = "\n"
): string {
    ksort($objects);
    $pdf = $header . $eol;
    $offsets = [];
    $maxObj = 0;

    foreach ($objects as $num => $body) {
        $offsets[$num] = strlen($pdf);
        if ($num > $maxObj) {
            $maxObj = $num;
        }
        $pdf .= "{$num} 0 obj{$eol}{$body}{$eol}endobj{$eol}";
    }

    $xrefOffset = strlen($pdf);
    $size = $maxObj + 1;
    $pdf .= "xref{$eol}0 {$size}{$eol}";
    $pdf .= sprintf("%010d %05d f %s", 0, 65535, $eol === "\n" ? "\n" : "\r\n");

    for ($i = 1; $i < $size; ++$i) {
        if (isset($offsets[$i])) {
            $pdf .= sprintf("%010d %05d n %s", $offsets[$i], 0, $eol === "\n" ? "\n" : "\r\n");
        } else {
            $pdf .= sprintf("%010d %05d f %s", 0, 65535, $eol === "\n" ? "\n" : "\r\n");
        }
    }

    $trailerParts = ['/Size ' . $size];
    foreach ($trailerExtra as $k => $v) {
        $trailerParts[] = "/{$k} {$v}";
    }
    $pdf .= "trailer{$eol}<< " . implode(' ', $trailerParts) . " >>{$eol}";
    $pdf .= "startxref{$eol}{$xrefOffset}{$eol}%%EOF{$eol}";

    return $leadingBytes . $pdf;
}

/**
 * Build a PDF stream object body with dictionary entries and payload.
 *
 * @param array<string, string> $dict
 */
function pdfStream(array $dict, string $data): string
{
    $dict['Length'] = (string) strlen($data);
    $entries = [];
    foreach ($dict as $k => $v) {
        $entries[] = "/{$k} {$v}";
    }
    return '<< ' . implode(' ', $entries) . " >>\nstream\n{$data}\nendstream";
}

/**
 * Encode ASCII bytes with a simple deterministic MSB-first 9-bit LZW stream (clear 256, bytes, EOD 257).
 * Uses only 9-bit codes for short payloads (< 250 bytes) so the encoder is simple and exact.
 */
function encodeSimpleLzw(string $data): string
{
    $codes = [256]; // Clear table
    $dict = [];
    for ($i = 0; $i < 256; ++$i) {
        $dict[chr($i)] = $i;
    }
    $nextCode = 258;
    $w = '';
    $len = strlen($data);

    for ($i = 0; $i < $len; ++$i) {
        $c = $data[$i];
        $wc = $w . $c;
        if (isset($dict[$wc])) {
            $w = $wc;
        } else {
            $codes[] = $dict[$w];
            if ($nextCode < 511) {
                $dict[$wc] = $nextCode++;
            }
            $w = $c;
        }
    }
    if ($w !== '') {
        $codes[] = $dict[$w];
    }
    $codes[] = 257; // EOD

    $bits = '';
    foreach ($codes as $code) {
        $bits .= sprintf('%09b', $code);
    }
    $rem = strlen($bits) % 8;
    if ($rem !== 0) {
        $bits .= str_repeat('0', 8 - $rem);
    }
    $out = '';
    for ($i = 0, $n = strlen($bits); $i < $n; $i += 8) {
        $out .= chr((int) bindec(substr($bits, $i, 8)));
    }
    return $out;
}

/**
 * Encode bytes using PDF RunLengthDecode format (literal runs + repeated runs + 128 EOD).
 */
function encodeRunLength(string $data): string
{
    $out = '';
    $len = strlen($data);
    $i = 0;
    while ($i < $len) {
        // Check for a run of >= 3 identical bytes
        $run = 1;
        while ($i + $run < $len && $data[$i + $run] === $data[$i] && $run < 128) {
            ++$run;
        }
        if ($run >= 3) {
            $out .= chr(257 - $run) . $data[$i];
            $i += $run;
            continue;
        }
        // Literal run up to 128 bytes until a 3+ repeat starts
        $litStart = $i;
        $litLen = 0;
        while ($i < $len && $litLen < 128) {
            if ($i + 2 < $len && $data[$i] === $data[$i + 1] && $data[$i] === $data[$i + 2]) {
                break;
            }
            ++$i;
            ++$litLen;
        }
        $out .= chr($litLen - 1) . substr($data, $litStart, $litLen);
    }
    $out .= chr(128); // EOD
    return $out;
}

/**
 * Encode bytes using PDF ASCII85 (base-85 with 'z' shortcut and '~>' EOD).
 */
function encodeAscii85(string $data): string
{
    $out = '';
    $len = strlen($data);
    for ($i = 0; $i < $len; $i += 4) {
        $chunk = substr($data, $i, 4);
        $chunkLen = strlen($chunk);
        if ($chunkLen === 4 && $chunk === "\x00\x00\x00\x00") {
            $out .= 'z';
            continue;
        }
        $padded = str_pad($chunk, 4, "\x00", STR_PAD_RIGHT);
        $val = (ord($padded[0]) << 24) | (ord($padded[1]) << 16) | (ord($padded[2]) << 8) | ord($padded[3]);
        $chars = [];
        for ($j = 4; $j >= 0; --$j) {
            $chars[$j] = chr(($val % 85) + 33);
            $val = intdiv($val, 85);
        }
        ksort($chars);
        $out .= substr(implode('', $chars), 0, $chunkLen + 1);
    }
    return $out . '~>';
}

/**
 * Assemble a PDF 1.5 with an XRef stream and an ObjStm compressed object stream.
 *
 * @param bool $usePngUpPredictor Whether to apply PNG Up predictor (Predictor 12, Columns 4) to the XRef stream
 */
function buildXrefStreamAndObjStmPdf(bool $usePngUpPredictor): string
{
    // Objects stored inside ObjStm (object 5):
    //   obj 1: Catalog
    //   obj 6: Info dictionary
    $obj1 = '<< /Type /Catalog /Pages 2 0 R >>';
    $obj6 = '<< /Title (Compressed Stream PDF) /Author (Jane Van Placeholder) >>';
    $objStmIndex = '1 0 6 ' . (strlen($obj1) + 1) . ' ';
    $objStmFirst = strlen($objStmIndex);
    $objStmRaw = $objStmIndex . $obj1 . ' ' . $obj6;
    $objStmCompressed = gzcompress($objStmRaw, 6);

    $content = "BT /F1 12 Tf 72 720 Td (From XRef Stream) Tj ET";

    $directObjects = [
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 7 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream(['Type' => '/ObjStm', 'N' => '2', 'First' => (string) $objStmFirst, 'Filter' => '/FlateDecode'], $objStmCompressed),
        7 => pdfStream([], $content),
    ];

    $pdf = "%PDF-1.5\n";
    $offsets = [];
    foreach ($directObjects as $num => $body) {
        $offsets[$num] = strlen($pdf);
        $pdf .= "{$num} 0 obj\n{$body}\nendobj\n";
    }

    $xrefObjNum = 8;
    $xrefOffset = strlen($pdf);
    $offsets[$xrefObjNum] = $xrefOffset;

    // W = [1 2 1] => 4 bytes per row: type (1B), field1 (2B big-endian), field2 (1B)
    // Entries for object numbers 0..8
    $rows = [
        [0, 0, 255],              // 0: free
        [2, 5, 0],                // 1: compressed in obj 5, index 0
        [1, $offsets[2], 0],      // 2: Pages
        [1, $offsets[3], 0],      // 3: Page
        [1, $offsets[4], 0],      // 4: Font
        [1, $offsets[5], 0],      // 5: ObjStm
        [2, 5, 1],                // 6: compressed in obj 5, index 1
        [1, $offsets[7], 0],      // 7: Content
        [1, $offsets[8], 0],      // 8: XRef stream itself
    ];

    $rawRows = [];
    foreach ($rows as $r) {
        $rawRows[] = [
            $r[0] & 0xFF,
            ($r[1] >> 8) & 0xFF,
            $r[1] & 0xFF,
            $r[2] & 0xFF,
        ];
    }

    if ($usePngUpPredictor) {
        $encodedStream = '';
        $prev = [0, 0, 0, 0];
        foreach ($rawRows as $row) {
            $encodedStream .= chr(2); // PNG Up filter byte
            for ($i = 0; $i < 4; ++$i) {
                $encodedStream .= chr(($row[$i] - $prev[$i]) & 0xFF);
            }
            $prev = $row;
        }
        $compressedXref = gzcompress($encodedStream, 6);
        $xrefDict = [
            'Type' => '/XRef',
            'Size' => '9',
            'Index' => '[0 9]',
            'W' => '[1 2 1]',
            'Root' => '1 0 R',
            'Info' => '6 0 R',
            'ID' => '[<01020304> <05060708>]',
            'Filter' => '/FlateDecode',
            'DecodeParms' => '<< /Predictor 12 /Columns 4 >>',
        ];
    } else {
        $encodedStream = '';
        foreach ($rawRows as $row) {
            $encodedStream .= chr($row[0]) . chr($row[1]) . chr($row[2]) . chr($row[3]);
        }
        $compressedXref = gzcompress($encodedStream, 6);
        $xrefDict = [
            'Type' => '/XRef',
            'Size' => '9',
            'W' => '[1 2 1]',
            'Root' => '1 0 R',
            'Info' => '6 0 R',
            'Filter' => '/FlateDecode',
        ];
    }

    $pdf .= "{$xrefObjNum} 0 obj\n" . pdfStream($xrefDict, $compressedXref) . "\nendobj\n";
    $pdf .= "startxref\n{$xrefOffset}\n%%EOF\n";

    return $pdf;
}

/**
 * Build all synthetic PDFs and return map of filename => raw PDF bytes.
 *
 * @return array<string, string>
 */
function buildAllSyntheticPdfs(): array
{
    $pdfs = [];

    // 1. simple_hello.pdf
    $pdfs['simple_hello.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (Hello, PDF world!) Tj ET'),
        6 => "<< /Title (Hello Document) /Author (Jane Van Placeholder) /Producer (SyntheticBuilder 1.0) /CreationDate (D:20261215120000Z) /ModDate (D:20261215133000+01'00') >>",
    ], ['Root' => '1 0 R', 'Info' => '6 0 R', 'ID' => '[<AABBCCDD> <11223344>]']);

    // 2. multipage.pdf (nested Pages tree, inherited fonts, empty middle page)
    $pdfs['multipage.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 3 >>',
        3 => '<< /Type /Pages /Parent 2 0 R /Resources << /Font << /F1 10 0 R >> >> /Kids [4 0 R 5 0 R] /Count 2 >>',
        4 => '<< /Type /Page /Parent 3 0 R /MediaBox [0 0 595 842] /Contents 7 0 R >>',
        5 => '<< /Type /Page /Parent 3 0 R /MediaBox [0 0 595 842] /Contents 8 0 R >>',
        6 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 10 0 R >> >> /Contents 9 0 R >>',
        7 => pdfStream([], 'BT /F1 12 Tf 50 750 Td (Page One Text) Tj ET'),
        8 => pdfStream([], ''),
        9 => pdfStream([], 'BT /F1 12 Tf 50 750 Td (Page Three Text) Tj ET'),
        10 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
    ], ['Root' => '1 0 R']);

    // 3. text_spacing_tj.pdf (TJ kerning adjustments)
    $pdfs['text_spacing_tj.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 4 Tf 72 720 Td [(He) 10 (llo) -30 (W) -60 (orld) -200 (Gap)] TJ ET'),
    ], ['Root' => '1 0 R']);

    // 4. text_layout_positioning.pdf (Tm, Td, TD, TL, T*, cm, q/Q, line breaks, tabs, spaces)
    $layoutStream = implode("\n", [
        'q',
        '1 0 0 1 10 20 cm',
        'BT',
        '/F1 12 Tf',
        '1 0 0 1 50 700 Tm',
        '(Alpha) Tj',
        '1 0 0 1 250 700 Tm',
        '(Beta) Tj',
        '0 -20 TD',
        '(Gamma) Tj',
        'T*',
        '(Delta) Tj',
        'ET',
        'Q',
        'BT',
        '/F2 10 Tf',
        '1 0 0 1 50 600 Tm',
        '(Footer) Tj',
        'ET',
    ]);
    $pdfs['text_layout_positioning.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R /F2 6 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], $layoutStream),
        6 => '<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>',
    ], ['Root' => '1 0 R']);

    // 5. escaped_strings.pdf (balanced parens, escapes, octal, hex, UTF-16BE BOM)
    $escapedStream = implode("\n", [
        'BT /F1 12 Tf 72 720 Td (Nested (parens) and \\(escaped\\) \\\\ slash) Tj ET',
        'BT /F1 12 Tf 72 700 Td (Octal \\101\\102\\103) Tj ET',
        'BT /F1 12 Tf 72 680 Td <48656C6C6F> Tj ET',
        'BT /F1 12 Tf 72 660 Td <FEFF00550054004620AC> Tj ET',
    ]);
    $pdfs['escaped_strings.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], $escapedStream),
    ], ['Root' => '1 0 R']);

    // 6. flate_content.pdf
    $flateBody = gzcompress('BT /F1 12 Tf 72 720 Td (Compressed with FlateDecode) Tj ET', 6);
    $pdfs['flate_content.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream(['Filter' => '/FlateDecode'], $flateBody),
    ], ['Root' => '1 0 R']);

    // 7. flate_chain_ascii85.pdf (chained filters + indirect /Filter reference)
    $chainedBody = encodeAscii85(gzcompress('BT /F1 12 Tf 72 720 Td (Chained ASCII85 and Flate) Tj ET', 6));
    $pdfs['flate_chain_ascii85.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream(['Filter' => '[/ASCII85Decode /FlateDecode]'], $chainedBody),
    ], ['Root' => '1 0 R']);

    // 8. ascii_hex_content.pdf
    $hexBody = strtoupper(bin2hex('BT /F1 12 Tf 72 720 Td (ASCIIHex Stream) Tj ET')) . '>';
    $pdfs['ascii_hex_content.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream(['Filter' => '/ASCIIHexDecode'], $hexBody),
    ], ['Root' => '1 0 R']);

    // 9. run_length_content.pdf
    $rleBody = encodeRunLength('BT /F1 12 Tf 72 720 Td (RunLength AAAAA Stream) Tj ET');
    $pdfs['run_length_content.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream(['Filter' => '/RunLengthDecode'], $rleBody),
    ], ['Root' => '1 0 R']);

    // 10. lzw_content.pdf
    $lzwBody = encodeSimpleLzw('BT /F1 12 Tf 72 720 Td (LZW Decoded Text) Tj ET');
    $pdfs['lzw_content.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream(['Filter' => '/LZWDecode'], $lzwBody),
    ], ['Root' => '1 0 R']);

    // 11. contents_array.pdf
    $pdfs['contents_array.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents [5 0 R 6 0 R] >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (First Part) Tj ET'),
        6 => pdfStream([], 'BT /F1 12 Tf 72 700 Td (Second Part) Tj ET'),
    ], ['Root' => '1 0 R']);

    // 12. tounicode_bfchar_bfrange.pdf (2-byte ToUnicode CMap with bfchar, multi-code-unit ligature, bfrange offset & array)
    $cmap2 = implode("\n", [
        '/CIDInit /ProcSet findresource begin',
        '12 dict begin',
        'begincmap',
        '1 begincodespacerange',
        '<0000> <FFFF>',
        'endcodespacerange',
        '3 beginbfchar',
        '<0003> <00660069>',
        '<0004> <20AC>',
        '<0005> <0020>',
        'endbfchar',
        '2 beginbfrange',
        '<0010> <0013> <0041>',
        '<0020> <0022> [<0058> <0059> <005A>]',
        'endbfrange',
        'endcmap',
        'end',
        'end',
    ]);
    $pdfs['tounicode_bfchar_bfrange.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 6 0 R >>',
        4 => '<< /Type /Font /Subtype /Type0 /BaseFont /SyntheticCID /ToUnicode 5 0 R >>',
        5 => pdfStream([], $cmap2),
        6 => pdfStream([], 'BT /F1 12 Tf 72 720 Td <000300050004000500100011001200130005002000210022> Tj ET'),
    ], ['Root' => '1 0 R']);

    // 13. tounicode_single_byte.pdf (1-byte ToUnicode CMap with unmapped glyph)
    $cmap1 = implode("\n", [
        'begincmap',
        '1 begincodespacerange',
        '<00> <FF>',
        'endcodespacerange',
        '2 beginbfchar',
        '<01> <0048>',
        '<02> <0069>',
        'endbfchar',
        'endcmap',
    ]);
    $pdfs['tounicode_single_byte.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 6 0 R >>',
        4 => '<< /Type /Font /Subtype /TrueType /BaseFont /SyntheticTT /ToUnicode 5 0 R >>',
        5 => pdfStream([], $cmap1),
        6 => pdfStream([], 'BT /F1 12 Tf 72 720 Td <01025A> Tj ET'),
    ], ['Root' => '1 0 R']);

    // 14. encoding_winansi.pdf
    $pdfs['encoding_winansi.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], "BT /F1 12 Tf 72 720 Td (Caf\xE9 \x80 \x93Hi\x94) Tj ET"),
    ], ['Root' => '1 0 R']);

    // 15. encoding_macroman.pdf
    $pdfs['encoding_macroman.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /MacRomanEncoding >>',
        5 => pdfStream([], "BT /F1 12 Tf 72 720 Td (Caf\x8E \xD2Hi\xD3) Tj ET"),
    ], ['Root' => '1 0 R']);

    // 16. encoding_standard.pdf
    $pdfs['encoding_standard.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /StandardEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (Standard ASCII 123) Tj ET'),
    ], ['Root' => '1 0 R']);

    // 17. encoding_differences.pdf (indirect /Type /Encoding + indirect without /Type /Encoding + inline encoding)
    $pdfs['encoding_differences.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R /F2 6 0 R /F3 8 0 R >> >> /Contents 9 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /CustomDiff1 /Encoding 5 0 R >>',
        5 => '<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [65 /Aacute /Euro 128 /fi] >>',
        6 => '<< /Type /Font /Subtype /TrueType /BaseFont /CustomDiff2 /Encoding 7 0 R >>',
        7 => '<< /BaseEncoding /MacRomanEncoding /Differences [65 /Oslash] >>',
        8 => '<< /Type /Font /Subtype /Type1 /BaseFont /InlineEncFont /Encoding << /BaseEncoding /WinAnsiEncoding >> >>',
        9 => pdfStream([], "BT /F1 12 Tf 72 720 Td (AB\x80) Tj /F2 12 Tf 72 700 Td (A) Tj ET"),
    ], ['Root' => '1 0 R']);

    // 18. font_widths.pdf
    $widthCmap = "begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n1 beginbfrange\n<41> <44> <0041>\nendbfrange\nendcmap\n";
    $pdfs['font_widths.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 6 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /MetricsFont /FirstChar 65 /LastChar 68 /Widths [600 650 700 720] /ToUnicode 5 0 R >>',
        5 => pdfStream([], $widthCmap),
        6 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (ABCD) Tj ET'),
    ], ['Root' => '1 0 R']);

    // 19. font_fallback_control.pdf (first font yields control char 0x01; second font decodes cleanly)
    $badCmap = "begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n1 beginbfchar\n<41> <0001>\nendbfchar\nendcmap\n";
    $goodCmap = "begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n1 beginbfchar\n<41> <004F>\nendbfchar\nendcmap\n";
    $pdfs['font_fallback_control.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R /F2 6 0 R >> >> /Contents 8 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /BadFont /ToUnicode 5 0 R >>',
        5 => pdfStream([], $badCmap),
        6 => '<< /Type /Font /Subtype /Type1 /BaseFont /GoodFont /ToUnicode 7 0 R >>',
        7 => pdfStream([], $goodCmap),
        8 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (A) Tj ET'),
    ], ['Root' => '1 0 R']);

    // 20. xobject_form.pdf (Form XObject + Image XObject)
    $pdfs['xobject_form.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> /XObject << /Fm1 6 0 R /Im1 7 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (Main Page) Tj ET /Fm1 Do /Im1 Do'),
        6 => pdfStream([
            'Type' => '/XObject',
            'Subtype' => '/Form',
            'BBox' => '[0 0 200 100]',
            'Resources' => '<< /Font << /F1 4 0 R >> >>',
        ], 'BT /F1 12 Tf 10 50 Td (Inside Form XObject) Tj ET'),
        7 => pdfStream([
            'Type' => '/XObject',
            'Subtype' => '/Image',
            'Width' => '2',
            'Height' => '2',
            'ColorSpace' => '/DeviceGray',
            'BitsPerComponent' => '8',
        ], "\x10\x20\x30\x40"),
    ], ['Root' => '1 0 R']);

    // 21. xobject_cycle_and_repeat.pdf (repeated Do + mutual cycle)
    $pdfs['xobject_cycle_and_repeat.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> /XObject << /FmA 6 0 R /FmB 7 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], '/FmA Do /FmA Do'),
        6 => pdfStream([
            'Type' => '/XObject',
            'Subtype' => '/Form',
            'BBox' => '[0 0 100 100]',
            'Resources' => '<< /Font << /F1 4 0 R >> /XObject << /FmB 7 0 R >> >>',
        ], 'BT /F1 12 Tf (PartA) Tj ET /FmB Do'),
        7 => pdfStream([
            'Type' => '/XObject',
            'Subtype' => '/Form',
            'BBox' => '[0 0 100 100]',
            'Resources' => '<< /Font << /F1 4 0 R >> /XObject << /FmA 6 0 R >> >>',
        ], 'BT /F1 12 Tf (PartB) Tj ET /FmA Do'),
    ], ['Root' => '1 0 R']);

    // 22. marked_actual_text.pdf
    $actualTextStream = implode("\n", [
        'BT /F1 12 Tf 72 720 Td',
        '/Span << /ActualText (Replacement Text) >> BDC',
        '(Ignored Underlying) Tj',
        'EMC',
        '0 -20 Td',
        '(After) Tj',
        'ET',
    ]);
    $pdfs['marked_actual_text.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], $actualTextStream),
    ], ['Root' => '1 0 R']);

    // 23. marked_reversed_chars.pdf
    $reversedStream = implode("\n", [
        'BT /F1 12 Tf 72 720 Td',
        '/ReversedChars BMC',
        '(olleH) Tj',
        'EMC',
        '0 -20 Td',
        '(World) Tj',
        'ET',
    ]);
    $pdfs['marked_reversed_chars.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], $reversedStream),
    ], ['Root' => '1 0 R']);

    // 24. inline_image.pdf
    $inlineImgStream = "BT /F1 12 Tf 72 720 Td (Before Image) Tj ET\n"
        . "BI /W 2 /H 2 /BPC 8 /CS /G ID \x00\xFF\x80\x40 EI\n"
        . "BT /F1 12 Tf 72 700 Td (After Image) Tj ET";
    $pdfs['inline_image.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], $inlineImgStream),
    ], ['Root' => '1 0 R']);

    // 25. metadata_info_and_xmp.pdf
    $xmpXml = <<<'XML'
<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:pdf="http://ns.adobe.com/pdf/1.3/"
    xmlns:xmpTPg="http://ns.adobe.com/xap/1.0/t/pg/"
    xmlns:stDim="http://ns.adobe.com/xap/1.0/sType/Dimensions#">
   <dc:format>application/pdf</dc:format>
   <dc:title><rdf:Alt><rdf:li xml:lang="x-default">XMP Title Value</rdf:li></rdf:Alt></dc:title>
   <dc:creator><rdf:Seq><rdf:li>Jane Van Placeholder</rdf:li></rdf:Seq></dc:creator>
   <dc:subject><rdf:Bag><rdf:li>alpha</rdf:li><rdf:li>beta</rdf:li><rdf:li>gamma</rdf:li></rdf:Bag></dc:subject>
   <pdf:Producer>Synthetic XMP Producer</pdf:Producer>
   <xmpTPg:MaxPageSize>
    <stDim:w>8.5</stDim:w>
    <stDim:h>11.0</stDim:h>
    <stDim:unit>Inches</stDim:unit>
   </xmpTPg:MaxPageSize>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>
XML;
    $pdfs['metadata_info_and_xmp.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (Metadata Page) Tj ET'),
        6 => "<< /Title (Info \xA0 Euro \x93 ligature) /Author (\xFE\xFF\x00J\x00a\x00n\x00e) /CreationDate (D:20261215123045+01'00') /ModDate (D:20261215000000Z) >>",
        7 => pdfStream(['Type' => '/Metadata', 'Subtype' => '/XML'], $xmpXml),
    ], ['Root' => '1 0 R', 'Info' => '6 0 R']);

    // 26. metadata_xmp_non_pdf_ignored.pdf
    $xmpJpeg = <<<'XML'
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/">
   <dc:format>image/jpeg</dc:format>
   <dc:title>Should Be Ignored</dc:title>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
XML;
    $xmpPdf = <<<'XML'
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/">
   <dc:format>application/pdf</dc:format>
   <dc:title>Kept PDF Metadata</dc:title>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
XML;
    $pdfs['metadata_xmp_non_pdf_ignored.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (XMP Filter) Tj ET'),
        6 => pdfStream(['Type' => '/Metadata', 'Subtype' => '/XML'], $xmpJpeg),
        7 => pdfStream(['Type' => '/Metadata', 'Subtype' => '/XML'], $xmpPdf),
    ], ['Root' => '1 0 R']);

    // 27. xref_incremental.pdf (incremental update with /Prev overriding content and /Info)
    $basePdf = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (Old Revision) Tj ET'),
        6 => '<< /Title (Old Title) >>',
    ], ['Root' => '1 0 R', 'Info' => '6 0 R']);
    // Extract base startxref offset
    preg_match('/startxref\n(\d+)\n%%EOF/', $basePdf, $m);
    $prevXrefOffset = (int) $m[1];
    $newObj5Offset = strlen($basePdf);
    $inc = "5 0 obj\n" . pdfStream([], 'BT /F1 12 Tf 72 720 Td (Updated Revision) Tj ET') . "\nendobj\n";
    $newObj6Offset = strlen($basePdf) + strlen($inc);
    $inc .= "6 0 obj\n<< /Title (Updated Title) >>\nendobj\n";
    $incXrefOffset = strlen($basePdf) + strlen($inc);
    $inc .= "xref\n5 2\n"
        . sprintf("%010d 00000 n \n", $newObj5Offset)
        . sprintf("%010d 00000 n \n", $newObj6Offset)
        . "trailer\n<< /Size 7 /Root 1 0 R /Info 6 0 R /Prev {$prevXrefOffset} >>\n"
        . "startxref\n{$incXrefOffset}\n%%EOF\n";
    $pdfs['xref_incremental.pdf'] = $basePdf . $inc;

    // 28. xref_stream_plain.pdf
    $pdfs['xref_stream_plain.pdf'] = buildXrefStreamAndObjStmPdf(false);

    // 29. xref_stream_png_up.pdf
    $pdfs['xref_stream_png_up.pdf'] = buildXrefStreamAndObjStmPdf(true);

    // 30. leading_junk.pdf
    $pdfs['leading_junk.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (After Leading Junk) Tj ET'),
    ], ['Root' => '1 0 R'], '%PDF-1.4', "LEADING_JUNK_PREFIX\n");

    // 31. encrypted_flag.pdf
    $pdfs['encrypted_flag.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (Ignore Encryption Works) Tj ET'),
    ], ['Root' => '1 0 R', 'Encrypt' => '99 0 R']);

    // 32. cyclic_pages.pdf
    $pdfs['cyclic_pages.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [2 0 R 3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (Survived Cycle) Tj ET'),
    ], ['Root' => '1 0 R']);

    // 33. deep_nested_array.pdf (40 levels of nested arrays)
    $nested = str_repeat('[', 40) . '1' . str_repeat(']', 40);
    $pdfs['deep_nested_array.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
        4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        5 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (After Nested) Tj ET'),
        6 => $nested,
    ], ['Root' => '1 0 R']);

    // 34. no_catalog_pages_fallback.pdf (only /Type /Page objects, no Catalog or Pages)
    $pdfs['no_catalog_pages_fallback.pdf'] = buildClassicPdf([
        1 => '<< /Type /Page /MediaBox [0 0 612 792] /Resources << /Font << /F1 2 0 R >> >> /Contents 3 0 R >>',
        2 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        3 => pdfStream([], 'BT /F1 12 Tf 72 720 Td (Fallback Page Only) Tj ET'),
    ], []);

    // 35. missing_catalog_error.pdf (valid PDF with objects, but no Catalog/Pages/Page)
    $pdfs['missing_catalog_error.pdf'] = buildClassicPdf([
        1 => '<< /Type /Custom /Value 42 >>',
    ], []);

    // 36. corrupt_flate_stream.pdf
    $pdfs['corrupt_flate_stream.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>',
        4 => pdfStream(['Filter' => '/FlateDecode'], 'NOT_VALID_ZLIB_BYTES'),
    ], ['Root' => '1 0 R']);

    // 37. decompress_limit_test.pdf (FlateDecode expanding to 4096 bytes of 'A')
    $bigFlate = gzcompress(str_repeat('A', 4096), 9);
    $pdfs['decompress_limit_test.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>',
        4 => pdfStream(['Filter' => '/FlateDecode'], $bigFlate),
    ], ['Root' => '1 0 R']);

    // 38. unsupported_filter_stream.pdf
    $pdfs['unsupported_filter_stream.pdf'] = buildClassicPdf([
        1 => '<< /Type /Catalog /Pages 2 0 R >>',
        2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        3 => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im1 4 0 R >> >> /Contents 5 0 R >>',
        4 => pdfStream(['Type' => '/XObject', 'Subtype' => '/Image', 'Width' => '1', 'Height' => '1', 'Filter' => '/DCTDecode'], "\xFF\xD8\xFF\xD9"),
        5 => pdfStream([], 'BT (With DCT Image) Tj ET'),
    ], ['Root' => '1 0 R']);

    foreach (['typed' => '/Type /Font', 'untyped' => ''] as $name => $type) {
        $pdfs["font_resource_{$name}.pdf"] = buildClassicPdf([
            1 => '<< /Type /Catalog /Pages 2 0 R >>',
            2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
            3 => '<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R /F2 4 0 R >> >> /Contents 5 0 R >>',
            4 => "<< {$type} /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 6 0 R >>",
            5 => pdfStream([], 'BT /F1 12 Tf (A) Tj /F2 12 Tf (A) Tj ET'),
            6 => pdfStream([], "1 begincodespacerange\n<00> <FF>\nendcodespacerange\n1 beginbfchar\n<41> <005A>\nendbfchar"),
        ], ['Root' => '1 0 R']);
    }

    $text = static fn(string $word): string => "BT /F1 12 Tf 100 700 Td ({$word}) Tj ET";
    foreach ([
        'form-spacing' => [$text('Before') . ' /X1 Do /X2 Do ' . $text('After'), [$text('Alpha'), $text('Beta ')]],
        'form-empty' => [$text('Before') . ' /X1 Do ' . $text('After'), ['q Q']],
        'line-move-no-leading' => ['BT /F1 12 Tf 1 0 0 1 100 700 Tm (one) Tj T* (two) Tj 5 0 Td T* (three) Tj ET', []],
        'line-move-leading' => ["BT /F1 12 Tf 14 TL 100 700 Td (one) Tj T* (two) Tj (three) ' ET", []],
        'line-move-first' => ['BT /F1 12 Tf 100 700 Td T* (one) Tj ET', []],
        'rotated-45' => ['BT /F1 12 Tf .7071 .7071 -.7071 .7071 100 100 Tm (one) Tj 40 0 Td (two) Tj 0 0 Td (three) Tj -80 0 Td (four) Tj ET', []],
    ] as $name => [$content, $forms]) {
        $objects = [
            1 => '<< /Type /Catalog /Pages 2 0 R >>',
            2 => '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
            4 => '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
            5 => pdfStream([], $content),
        ];
        $refs = '';
        foreach ($forms as $index => $form) {
            $refs .= sprintf(' /X%d %d 0 R', $index + 1, $index + 6);
            $objects[$index + 6] = pdfStream([
                'Type' => '/XObject', 'Subtype' => '/Form', 'BBox' => '[0 0 600 800]',
                'Resources' => '<< /Font << /F1 4 0 R >> >>',
            ], $form);
        }
        $objects[3] = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 5 0 R /Resources << /Font << /F1 4 0 R >> /XObject <<{$refs} >> >> >>";
        $pdfs["{$name}.pdf"] = buildClassicPdf($objects, ['Root' => '1 0 R']);
    }

    ksort($pdfs);
    return $pdfs;
}
