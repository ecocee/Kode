# `docs/site` — the website's build inputs

`status.json` is generated. Do not edit it by hand:

```bash
python3 scripts/site_status.py           # rewrite it
python3 scripts/site_status.py --check   # exit 1 when it is stale (CI)
```

It carries the facts a marketing or documentation page needs and that the
repository already maintains: the version, the measured baseline, the
implemented areas with the evidence behind each, the deliberate limits, and the
platform matrix with its status. A site build that reads this file cannot
advertise a construct as working while `docs/STATUS.md` lists it as a limit, and
cannot show last release's version a week after the compiler moved.

`build.sh` is unrelated to that: it renders the specification, ADRs and guides
into `out/` with AWK for local reading, is git-ignored, and is not deployed
anywhere. See [PLAN-website.md](../planning/PLAN-website.md) for how `kode.ecocee.in` is
built and what would make it read `status.json`.
