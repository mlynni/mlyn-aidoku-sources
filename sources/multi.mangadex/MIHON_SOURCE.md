# Mihon Source Reference: MangaDex

- **Mihon Path:** `src/all/mangadex`
- **Mihon Version Code:** `9`
- **Aidoku Suggested ID:** `multi.mangadex`
- **Base URL:** https://mangadex.org
- **Languages (61):** af, ar, az, be, bg, bn, ca, cs, cv, da, de, el, en, eo, es, es-419, et, eu, fa, fi, fil, fr, ga, he, hi, hr, hu, id, it, ja, jv, ka, kk, ko, la, lt, mn, ms, my, ne, nl, no, pl, pt, pt-BR, ro, ru, sk, sq, sr, sv, ta, te, th, tr, uk, ur, uz, vi, zh-Hans, zh-Hant
- **Content Rating:** Contains NSFW / Mixed (1)
- **Architecture:** Custom (Filter.CheckBox, Filter.Group<Tag>, Filter.Group<TagMode>, Filter.TriState, KeiSource)

## Extracted Kotlin Files
- `src/eu/kanade/tachiyomi/extension/all/mangadex/Dto.kt`
- `src/eu/kanade/tachiyomi/extension/all/mangadex/Filters.kt`
- `src/eu/kanade/tachiyomi/extension/all/mangadex/MangaDex.kt`

## Extracted Assets
- `assets/i18n/messages_en.properties`
- `assets/i18n/messages_es.properties`
- `assets/i18n/messages_pt_br.properties`
- `assets/i18n/messages_ru.properties`

## Endpoints & URLs
- `https://api.mangadex.org`
- `https://bookwalker.jp/$it`
- `https://uploads.mangadex.org/covers/$id/$it${preferences.coverQuality}`

## Filter Classes
- `AuthorFilter`
- `CreatedWithinFilter`
- `HasAvailableChaptersFilter`
- `SortFilter`
