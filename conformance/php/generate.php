<?php

declare(strict_types=1);

/**
 * Black-box PHP conformance fixture generator for smalot/pdfparser v2.15.0.
 *
 * Calls only smalot/pdfparser's public API on our own synthetic PDFs built by
 * build_pdfs.php and writes deterministic fixtures to ../fixtures/.
 */

require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/build_pdfs.php';

use Smalot\PdfParser\Config;
use Smalot\PdfParser\Document;
use Smalot\PdfParser\Element\ElementArray;
use Smalot\PdfParser\Element\ElementBoolean;
use Smalot\PdfParser\Element\ElementDate;
use Smalot\PdfParser\Element\ElementHexa;
use Smalot\PdfParser\Element\ElementName;
use Smalot\PdfParser\Element\ElementNull;
use Smalot\PdfParser\Element\ElementNumeric;
use Smalot\PdfParser\Element\ElementString;
use Smalot\PdfParser\Element\ElementStruct;
use Smalot\PdfParser\Element\ElementXRef;
use Smalot\PdfParser\Encoding;
use Smalot\PdfParser\Encoding\PDFDocEncoding;
use Smalot\PdfParser\Font;
use Smalot\PdfParser\Header;
use Smalot\PdfParser\Parser;
use Smalot\PdfParser\RawData\FilterHelper;

date_default_timezone_set('UTC');

$casesDir = dirname(__DIR__) . '/cases';
$outDir = dirname(__DIR__) . '/fixtures';
$pdfsDir = $outDir . '/pdfs';

@mkdir($outDir, 0o755, true);
@mkdir($pdfsDir, 0o755, true);

// Remove stale files in fixtures/pdfs before writing fresh deterministic synthetic PDFs
foreach (glob($pdfsDir . '/*.pdf') ?: [] as $oldPdf) {
    unlink($oldPdf);
}

$syntheticPdfs = buildAllSyntheticPdfs();
foreach ($syntheticPdfs as $filename => $bytes) {
    file_put_contents($pdfsDir . '/' . $filename, $bytes);
}

$installed = json_decode((string) file_get_contents(__DIR__ . '/vendor/composer/installed.json'), true, flags: JSON_THROW_ON_ERROR);
$packages = [];
foreach ($installed['packages'] ?? $installed as $package) {
    if ($package['name'] === 'smalot/pdfparser') {
        $packages[$package['name']] = $package['version'];
    }
}
ksort($packages);

$generatedBy = [
    'format_version' => 1,
    'generator' => 'conformance/php/generate.php',
    'php' => PHP_VERSION,
    'packages' => $packages,
];

// Remove stale group json files
foreach (glob($outDir . '/*.json') ?: [] as $oldJson) {
    unlink($oldJson);
}

$caseFiles = glob($casesDir . '/*.json') ?: [];
sort($caseFiles);

$manifestFiles = [];
$totalCases = 0;

foreach ($caseFiles as $file) {
    $group = basename($file, '.json');
    $spec = json_decode((string) file_get_contents($file), true, flags: JSON_THROW_ON_ERROR);
    $outCases = [];

    foreach ($spec['cases'] as $case) {
        $expected = dispatchCase($case, $syntheticPdfs, $pdfsDir);
        $entry = [
            'id' => $case['id'],
            'ability' => $case['ability'],
            'op' => $case['op'],
            'input' => $case['input'] ?? new stdClass(),
            'expected' => $expected,
        ];
        if (isset($case['notes'])) {
            $entry['notes'] = $case['notes'];
        }
        $outCases[] = $entry;
    }

    $fixture = [
        'generated_by' => $generatedBy,
        'group' => $group,
        'cases' => $outCases,
    ];

    $json = json_encode($fixture, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR) . "\n";
    file_put_contents($outDir . '/' . $group . '.json', $json);

    $manifestFiles[$group . '.json'] = count($outCases);
    $totalCases += count($outCases);
}

ksort($manifestFiles);
$manifest = [
    'format_version' => 1,
    'generated_by' => $generatedBy,
    'pdfs' => array_keys($syntheticPdfs),
    'files' => $manifestFiles,
    'total_cases' => $totalCases,
];

file_put_contents(
    $outDir . '/manifest.json',
    json_encode($manifest, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR) . "\n"
);

/**
 * Build a Config instance from optional case config overrides.
 *
 * @param array<string, mixed> $overrides
 */
function buildConfig(array $overrides): Config
{
    $config = new Config();
    if (array_key_exists('font_space_limit', $overrides)) {
        $config->setFontSpaceLimit((int) $overrides['font_space_limit']);
    }
    if (array_key_exists('horizontal_offset', $overrides)) {
        $config->setHorizontalOffset((string) $overrides['horizontal_offset']);
    }
    if (array_key_exists('pdf_whitespaces', $overrides)) {
        $config->setPdfWhitespaces((string) $overrides['pdf_whitespaces']);
    }
    if (array_key_exists('pdf_whitespaces_regex', $overrides)) {
        $config->setPdfWhitespacesRegex((string) $overrides['pdf_whitespaces_regex']);
    }
    if (array_key_exists('retain_image_content', $overrides)) {
        $config->setRetainImageContent((bool) $overrides['retain_image_content']);
    }
    if (array_key_exists('decode_memory_limit', $overrides)) {
        $config->setDecodeMemoryLimit((int) $overrides['decode_memory_limit']);
    }
    if (array_key_exists('max_nesting_depth', $overrides)) {
        $config->setMaxNestingDepth((int) $overrides['max_nesting_depth']);
    }
    if (array_key_exists('data_tm_font_info', $overrides)) {
        $config->setDataTmFontInfoHasToBeIncluded((bool) $overrides['data_tm_font_info']);
    }
    if (array_key_exists('ignore_encryption', $overrides)) {
        $config->setIgnoreEncryption((bool) $overrides['ignore_encryption']);
    }
    return $config;
}

/**
 * Build a Parser instance from case input.
 *
 * @param array<string, mixed> $input
 */
function buildParser(array $input): Parser
{
    $cfg = isset($input['cfg']) && is_array($input['cfg']) ? $input['cfg'] : [];
    $config = isset($input['config']) && is_array($input['config']) ? buildConfig($input['config']) : new Config();
    return new Parser($cfg, $config);
}

/**
 * Parse a synthetic PDF named in $input['pdf'] or raw bytes in $input['raw_base64'] / $input['raw'].
 *
 * @param array<string, mixed> $input
 * @param array<string, string> $syntheticPdfs
 */
function parseInputDocument(array $input, array $syntheticPdfs): Document
{
    $parser = buildParser($input);
    if (isset($input['pdf'])) {
        $name = (string) $input['pdf'];
        if (!isset($syntheticPdfs[$name])) {
            throw new InvalidArgumentException("Unknown synthetic PDF: {$name}");
        }
        return $parser->parseContent($syntheticPdfs[$name]);
    }
    if (isset($input['raw_base64'])) {
        $raw = base64_decode((string) $input['raw_base64'], true);
        if ($raw === false) {
            throw new InvalidArgumentException('Invalid raw_base64');
        }
        return $parser->parseContent($raw);
    }
    return $parser->parseContent((string) ($input['raw'] ?? ''));
}

/**
 * Normalize PHP values into deterministic JSON-safe values.
 */
function normalizeValue(mixed $val): mixed
{
    if (is_array($val)) {
        $out = [];
        foreach ($val as $k => $v) {
            $out[$k] = normalizeValue($v);
        }
        return $out;
    }
    if (is_float($val)) {
        return round($val, 6);
    }
    if (is_string($val)) {
        if (!mb_check_encoding($val, 'UTF-8')) {
            return ['_base64' => base64_encode($val)];
        }
        return $val;
    }
    if ($val instanceof DateTimeInterface) {
        return $val->format('c');
    }
    if (is_int($val) || is_bool($val) || $val === null) {
        return $val;
    }
    return (string) $val;
}

/**
 * Execute one black-box conformance case and return its recorded outcome.
 *
 * @param array<string, mixed> $case
 * @param array<string, string> $syntheticPdfs
 * @return array<string, mixed>
 */
function dispatchCase(array $case, array $syntheticPdfs, string $pdfsDir): array
{
    $op = (string) $case['op'];
    $input = is_array($case['input'] ?? null) ? $case['input'] : [];

    try {
        $value = match ($op) {
            'config.defaults' => (function (): array {
                $c = new Config();
                return [
                    'font_space_limit' => $c->getFontSpaceLimit(),
                    'horizontal_offset' => $c->getHorizontalOffset(),
                    'pdf_whitespaces_hex' => bin2hex($c->getPdfWhitespaces()),
                    'pdf_whitespaces_regex' => $c->getPdfWhitespacesRegex(),
                    'retain_image_content' => $c->getRetainImageContent(),
                    'decode_memory_limit' => $c->getDecodeMemoryLimit(),
                    'max_nesting_depth' => $c->getMaxNestingDepth(),
                    'data_tm_font_info' => $c->getDataTmFontInfoHasToBeIncluded(),
                    'ignore_encryption' => $c->getIgnoreEncryption(),
                ];
            })(),

            'parser.parse_file_text' => (function () use ($input, $pdfsDir): string {
                $parser = buildParser($input);
                $doc = $parser->parseFile($pdfsDir . '/' . $input['pdf']);
                return $doc->getText();
            })(),

            'parser.parse_content_summary' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $ids = array_keys($doc->getObjects());
                sort($ids);
                return [
                    'object_count' => count($ids),
                    'object_ids' => $ids,
                    'page_count' => count($doc->getPages()),
                    'text' => $doc->getText(),
                ];
            })(),

            'parser.parse_content_only' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $ids = array_keys($doc->getObjects());
                sort($ids);
                return [
                    'object_count' => count($ids),
                    'object_ids' => $ids,
                ];
            })(),

            'document.get_text' => (function () use ($input, $syntheticPdfs): string {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $limit = array_key_exists('page_limit', $input) ? $input['page_limit'] : null;
                return $doc->getText($limit === null ? null : (int) $limit);
            })(),

            'document.get_pages_summary' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $pages = $doc->getPages();
                $out = [];
                foreach ($pages as $p) {
                    $out[] = [
                        'page_number' => $p->getPageNumber(),
                        'text' => $p->getText(),
                        'text_array' => $p->getTextArray(),
                        'font_keys' => array_values(array_keys($p->getFonts())),
                    ];
                }
                return $out;
            })(),

            'document.get_details' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $details = normalizeValue($doc->getDetails());
                ksort($details);
                return $details;
            })(),

            'document.xmp_direct' => (function () use ($input): array {
                $doc = new Document();
                foreach ((array) $input['packets'] as $xml) {
                    $doc->extractXMPMetadata((string) $xml);
                }
                $doc->init();
                $details = normalizeValue($doc->getDetails());
                ksort($details);
                return $details;
            })(),

            'document.get_objects_by_type' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $type = (string) $input['type'];
                $subtype = isset($input['subtype']) ? (string) $input['subtype'] : null;
                $objs = $doc->getObjectsByType($type, $subtype);
                $ids = array_keys($objs);
                sort($ids);
                return [
                    'has' => $doc->hasObjectsByType($type, $subtype),
                    'ids' => $ids,
                ];
            })(),

            'document.get_object_by_id' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $obj = $doc->getObjectById((string) $input['id']);
                if ($obj === null) {
                    return ['found' => false];
                }
                $content = $obj->getContent();
                return [
                    'found' => true,
                    'class' => (new ReflectionClass($obj))->getShortName(),
                    'details' => normalizeValue($obj->getDetails(false)),
                    'content_len' => $content === null ? null : strlen($content),
                    'content_hex' => $content === null ? null : bin2hex($content),
                ];
            })(),

            'document.get_dictionary_keys' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $dict = $doc->getDictionary();
                $summary = [];
                foreach ($dict as $type => $entry) {
                    $allIds = array_keys($entry['all']);
                    sort($allIds);
                    $subtypes = [];
                    foreach ($entry['subtype'] as $st => $stObjs) {
                        $stIds = array_keys($stObjs);
                        sort($stIds);
                        $subtypes[$st] = $stIds;
                    }
                    ksort($subtypes);
                    $summary[$type] = ['all' => $allIds, 'subtype' => $subtypes];
                }
                ksort($summary);
                return $summary;
            })(),

            'document.get_fonts_summary' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $fonts = $doc->getFonts();
                $out = [];
                foreach ($fonts as $id => $font) {
                    $out[$id] = [
                        'name' => $font->getName(),
                        'type' => $font->getType(),
                        'details' => normalizeValue($font->getDetails(false)),
                    ];
                }
                ksort($out);
                $first = $doc->getFirstFont();
                return [
                    'first_font_name' => $first ? $first->getName() : null,
                    'fonts' => $out,
                ];
            })(),

            'document.get_trailer' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $details = normalizeValue($doc->getTrailer()->getDetails(false));
                ksort($details);
                return $details;
            })(),

            'page.get_text' => (function () use ($input, $syntheticPdfs): string {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $page = $doc->getPages()[(int) ($input['page_index'] ?? 0)];
                return $page->getText();
            })(),

            'page.get_text_array' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $page = $doc->getPages()[(int) ($input['page_index'] ?? 0)];
                return normalizeValue($page->getTextArray());
            })(),

            'page.get_details' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $page = $doc->getPages()[(int) ($input['page_index'] ?? 0)];
                $details = normalizeValue($page->getDetails((bool) ($input['deep'] ?? true)));
                ksort($details);
                return $details;
            })(),

            'page.get_xobjects' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $page = $doc->getPages()[(int) ($input['page_index'] ?? 0)];
                $xobjs = $page->getXObjects();
                $out = [];
                foreach ($xobjs as $key => $obj) {
                    $content = $obj->getContent();
                    $out[$key] = [
                        'class' => (new ReflectionClass($obj))->getShortName(),
                        'content_len' => $content === null ? null : strlen($content),
                        'text' => $obj->getText($page),
                    ];
                }
                ksort($out);
                return $out;
            })(),

            'page.get_data_tm' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $page = $doc->getPages()[(int) ($input['page_index'] ?? 0)];
                return normalizeValue($page->getDataTm());
            })(),

            'page.get_text_xy' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $page = $doc->getPages()[(int) ($input['page_index'] ?? 0)];
                $x = array_key_exists('x', $input) && $input['x'] !== null ? (float) $input['x'] : null;
                $y = array_key_exists('y', $input) && $input['y'] !== null ? (float) $input['y'] : null;
                $xe = (float) ($input['x_error'] ?? 0.0);
                $ye = (float) ($input['y_error'] ?? 0.0);
                return normalizeValue($page->getTextXY($x, $y, $xe, $ye));
            })(),

            'page.get_data_commands' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $page = $doc->getPages()[(int) ($input['page_index'] ?? 0)];
                return normalizeValue($page->getDataCommands());
            })(),

            'font.calculate_text_width' => (function () use ($input, $syntheticPdfs): array {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $font = $doc->getFirstFont();
                if ($font === null) {
                    throw new RuntimeException('No font found');
                }
                $missing = [];
                $width = $font->calculateTextWidth((string) $input['text'], $missing);
                return [
                    'width' => $width,
                    'missing' => $missing,
                ];
            })(),

            'font.translate_char' => (function () use ($input, $syntheticPdfs): string {
                $doc = parseInputDocument($input, $syntheticPdfs);
                $font = $doc->getFirstFont();
                if ($font === null) {
                    throw new RuntimeException('No font found');
                }
                $bytes = hex2bin((string) $input['hex']);
                if ($bytes === false) {
                    throw new InvalidArgumentException('Invalid hex');
                }
                return (string) $font->translateChar($bytes, (bool) ($input['use_default'] ?? true));
            })(),

            'font.static_helper' => (function () use ($input): mixed {
                $fn = (string) $input['fn'];
                return match ($fn) {
                    'decodeOctal' => normalizeValue(Font::decodeOctal((string) $input['arg'])),
                    'decodeHexadecimal' => normalizeValue(Font::decodeHexadecimal((string) $input['arg'], (bool) ($input['add_braces'] ?? false))),
                    'decodeEntities' => normalizeValue(Font::decodeEntities((string) $input['arg'])),
                    'decodeUnicode' => normalizeValue(Font::decodeUnicode((string) hex2bin((string) $input['hex']))),
                    'uchr' => Font::uchr($input['code']),
                    'uchr_inf' => Font::uchr(INF),
                    'uchr_nan' => Font::uchr(NAN),
                    default => throw new InvalidArgumentException("Unknown font helper: {$fn}"),
                };
            })(),

            'encoding.pdf_doc_to_utf8' => (function () use ($input): string {
                $bytes = hex2bin((string) $input['hex']);
                if ($bytes === false) {
                    throw new InvalidArgumentException('Invalid hex');
                }
                return PDFDocEncoding::convertPDFDoc2UTF8($bytes);
            })(),

            'encoding.object_translate' => (function () use ($input): array {
                $doc = new Document();
                $header = Header::parse((string) $input['header'], $doc);
                $enc = new Encoding($doc, $header);
                $enc->init();
                $results = [];
                foreach ((array) $input['codes'] as $code) {
                    $results[(string) $code] = $enc->translateChar((int) $code);
                }
                return [
                    'details' => normalizeValue($enc->getDetails(false)),
                    'translations' => $results,
                ];
            })(),

            'filter.available' => (new FilterHelper())->getAvailableFilters(),

            'filter.decode' => (function () use ($input): array {
                $fh = new FilterHelper();
                $data = isset($input['data_hex'])
                    ? (string) hex2bin((string) $input['data_hex'])
                    : (isset($input['data_flate_text'])
                        ? (string) gzcompress((string) $input['data_flate_text'], 6)
                        : (isset($input['data_lzw_text'])
                            ? encodeSimpleLzw((string) $input['data_lzw_text'])
                            : (isset($input['data_rle_text'])
                                ? encodeRunLength((string) $input['data_rle_text'])
                                : (isset($input['data_repeat_hex'])
                                    ? str_repeat((string) hex2bin((string) $input['data_repeat_hex']), (int) $input['repeat'])
                                    : (string) ($input['data'] ?? '')))));
                $limit = (int) ($input['decode_memory_limit'] ?? 0);
                $decoded = $fh->decodeFilter((string) $input['filter'], $data, $limit);
                return [
                    'hex' => bin2hex($decoded),
                    'utf8' => mb_check_encoding($decoded, 'UTF-8') ? $decoded : null,
                ];
            })(),

            'element.parse' => (function () use ($input): mixed {
                $kind = (string) $input['kind'];
                $raw = (string) $input['raw'];
                $doc = new Document();
                $offset = 0;
                $el = match ($kind) {
                    'date' => ElementDate::parse($raw, $doc, $offset),
                    'string' => ElementString::parse($raw, $doc, $offset),
                    'hexa' => ElementHexa::parse($raw, $doc, $offset),
                    'name' => ElementName::parse($raw, $doc, $offset),
                    'numeric' => ElementNumeric::parse($raw, $doc, $offset),
                    'boolean' => ElementBoolean::parse($raw, $doc, $offset),
                    'null' => ElementNull::parse($raw, $doc, $offset),
                    'xref' => ElementXRef::parse($raw, $doc, $offset),
                    'array' => ElementArray::parse($raw, $doc, $offset),
                    'struct' => ElementStruct::parse($raw, $doc, $offset),
                    'header' => Header::parse($raw, $doc, $offset),
                    default => throw new InvalidArgumentException("Unknown element kind: {$kind}"),
                };
                if ($el === false) {
                    return ['matched' => false, 'offset' => $offset];
                }
                if ($el instanceof Header) {
                    return [
                        'matched' => true,
                        'offset' => $offset,
                        'details' => normalizeValue($el->getDetails(true)),
                    ];
                }
                if ($el instanceof ElementArray) {
                    return [
                        'matched' => true,
                        'offset' => $offset,
                        'string' => (string) $el,
                        'details' => normalizeValue($el->getDetails(true)),
                    ];
                }
                return [
                    'matched' => true,
                    'offset' => $offset,
                    'class' => (new ReflectionClass($el))->getShortName(),
                    'string' => normalizeValue((string) $el),
                    'content' => normalizeValue($el->getContent()),
                ];
            })(),

            default => throw new InvalidArgumentException("Unknown op: {$op}"),
        };

        return [
            'status' => 'ok',
            'value' => $value,
        ];
    } catch (Throwable $e) {
        return [
            'status' => 'error',
            'exception' => (new ReflectionClass($e))->getShortName(),
            'message' => $e->getMessage(),
        ];
    }
}
