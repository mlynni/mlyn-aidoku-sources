# Mihon Source Reference: MangaFire

- **Mihon Path:** `src/all/mangafire`
- **Mihon Version Code:** `44`
- **Aidoku Suggested ID:** `multi.mangafire`
- **Base URL:** https://mangafire.to
- **Languages (7):** en, es, es-419, fr, ja, pt, pt-BR
- **Content Rating:** Contains NSFW / Mixed (1)
- **Architecture:** Custom (Filter.CheckBox, Filter.TriState, KeiSource)

## Extracted Kotlin Files
- `src/eu/kanade/tachiyomi/extension/all/mangafire/ChallengeSolverInterceptor.kt`
- `src/eu/kanade/tachiyomi/extension/all/mangafire/Dto.kt`
- `src/eu/kanade/tachiyomi/extension/all/mangafire/Filters.kt`
- `src/eu/kanade/tachiyomi/extension/all/mangafire/MangaFire.kt`
- `src/eu/kanade/tachiyomi/extension/all/mangafire/VrfSigner.kt`

## Extracted Assets
- `assets/solver.html`

## Endpoints & URLs
- `$baseUrl/api/v2/$endpoint`
- `$baseUrl/api/v2/filter-options`
- `$baseUrl/api/v2/tags`
- `$baseUrl/api/v2/titles`
- `$baseUrl/api/v2/titles/$hid`
- `$baseUrl/api/v2/titles/$hid/chapters`
- `$baseUrl/api/v2/titles/$hid/volumes`
- `$baseUrl/api/v2/titles/${getHid(manga.url)}/recommendations`
- `https://${request.url.host}`
- `https://${url.host}`
- `https://${url.host}/@waf/solver`

## Filter Classes
- `AuthorFilter`
- `ContentRatingFilter`
- `DemographicFilter`
- `FilterOptionDto`
- `FilterOptionsDto`
- `FilterOptionsResponse`
- `GenreFilter`
- `GenreModeFilter`
- `MinChapterFilter`
- `SortFilter`
- `StatusFilter`
- `ThemeFilter`
- `TypeFilter`
- `UriMultiSelectFilter`
- `UriTriSelectFilter`
- `YearFromFilter`
- `YearToFilter`

## Custom Headers
- `Accept: application/json`
