# Conformance

PHP is the oracle. The pinned PHP project in `php/` builds deterministic synthetic PDFs from scratch
(`php/build_pdfs.php`), runs every case in `cases/` through `smalot/pdfparser` (`v2.15.0`, `LGPL-3.0`)
via its public API only, and writes the observed outputs plus the synthetic PDFs to `fixtures/`. Both
`laravel-rust-pdf-parser` (fixture owner) and `laravel-go-pdf-parser` (follower via
`scripts/kit parity sync`) test against these fixtures.

```text
conformance/
├── cases/       inputs, one case per call or scenario, each with a stable id and ability id
├── php/         the Composer project pinning smalot/pdfparser v2.15.0 and the synthetic PDF builder
├── fixtures/    PHP's observed output and synthetic PDFs, generated and committed (format_version 1)
└── generate.sh  the regeneration command named in parity.toml
```

## Fixture count rule

`[fixtures] count` in `parity.toml` is the total number of case entries summed across all group JSON
files in `conformance/fixtures/` (equal to `total_cases` in `conformance/fixtures/manifest.json`).

## Independent implementation boundary

- Every PDF in `conformance/fixtures/pdfs/` is synthesized programmatically from minimal ISO 32000-1
  objects by `conformance/php/build_pdfs.php`; no upstream test PDFs or external documents are used.
- `conformance/php/generate.php` calls only `smalot/pdfparser`'s public API as a black box.
- Implementers MUST NOT inspect `conformance/php/vendor/` or upstream PHP source.

## Regenerate and check

Regenerate in the pinned Docker image (`[environment] image` in `parity.toml`), then verify zero diff:

```sh
scripts/kit parity regenerate
scripts/kit parity check     # fails if committed fixtures differ from what PHP generates
```

Never edit a fixture by hand. See `design/SPEC.md` and the `php-parity` skill.

## Hosts whose containers cannot resolve names

`scripts/kit parity regenerate` runs the image on Docker's default bridge network. On a host where
that network cannot resolve public names, run the same commands with host networking and hand the
files back to your user:

```sh
docker run --rm --network host -v "$PWD:/work" -w /work -e COMPOSER_ALLOW_SUPERUSER=1 \
  --entrypoint sh "$(grep '^image' parity.toml | cut -d'"' -f2)" \
  -c 'install-php-extensions @composer >/dev/null && conformance/generate.sh; rc=$?; chown -R '"$(id -u):$(id -g)"' /work/conformance; exit $rc'
```

The result is the same; the pinned image and the lock file decide the output.
