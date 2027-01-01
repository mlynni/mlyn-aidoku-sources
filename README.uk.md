# Mlyn Aidoku Sources

<sub>[English](README.md) · Українська</sub>

Персональний репозиторій джерел для [Aidoku](https://github.com/Aidoku/Aidoku), портованих із розширень Mihon (`keiyoushi/extensions-source`) та адаптованих у формат Rust/WebAssembly (`.aix`). Список сфокусований виключно на 17 екстеншенах для щоденного читання, без розпилення на сотні зайвих джерел.

## Використання

На пристрої з Aidoku (`0.7+`, для Comix та MangaDotNet v20 — `0.8.4+`, для Mangadotnet v10 — `0.9.0+`) відкрийте [https://mlynni.github.io/mlyn-aidoku-sources/](https://mlynni.github.io/mlyn-aidoku-sources/) і натисніть кнопку **Add Sources to Aidoku**, щоб додати список напряму в додаток.

Або перейдіть у **Settings → Source Lists** у додатку Aidoku та вставте:

```text
https://mlynni.github.io/mlyn-aidoku-sources/index.min.json
```

Резервне raw-дзеркало (`gh-pages`):

```text
https://raw.githubusercontent.com/mlynni/mlyn-aidoku-sources/gh-pages/index.min.json
```

## Джерела (17)

| Джерело | ID | Версія | Мови | Мін. Aidoku | Базовий URL | Примітки |
|---|---|---:|---|---:|---|---|
| Atsumaru | `en.atsumaru` | `v19` | `en` | `0.7.1` | https://atsu.moe | Пряме JSON API (`.avif` обкладинки, `Read in One Sitting`, захист Safari UA) |
| Comix | `en.comix` | `v47` | `en` | `0.8.4` | https://comix.li | Швидкий підписаний API (`SiteKey`/`SecureKey`, `x-enc` v3 binary deflate), автоперемикання груп глав, оновлення домену через `comix.name` + `/robots.txt` WebView фолбек |
| Kagane | `multi.kagane` | `v28` | 15 мов | `0.8.4` | https://kagane.moe | Манхва та манґа, Data Saver, CF warmup і повноекранна верифікація |
| MANGA Plus | `multi.mangaplus` | `v7` | 9 мов | `0.7.2` | https://mangaplus.shueisha.co.jp | Офіційні релізи Shueisha, журнали та статус за розкладом |
| Mangaball | `multi.mangaball` | `v19` | 34 мови (incl. `uk`) | `0.7.1` | https://mangaball.net | Мульти-CDN фолбек постерів і `.512.jpg` |
| MangaBat | `en.mangabat` | `v9` | `en` | `0.7.1` | https://www.mangabats.com | Шаблон `mangabox` |
| MangaDex | `multi.mangadex` | `v19` | 54 мови (incl. `uk`, `en`) | `0.7.1` | https://mangadex.org | Публічне API |
| MangaDotNet | `en.mangadot` | `v23` | 43 мови (incl. `uk`) | `0.8.3` | https://mangadot.to | Групування глав під одну команду та CF HTML warmup |
| Mangadotnet | `multi.mangadotnet` | `v14` | 43 мови (incl. `uk`) | `0.9.0` | https://mangadot.to | Варіант під Aidoku 0.9.0+ із CF HTML warmup |
| MangaFire | `multi.mangafire` | `v17` | 7 мов | `0.8.4` | https://mangafire.to | Мультимовний каталог (`/api/v2` динамічні ключі через WebView + AES-256-GCM) |
| Mangago | `en.mangago` | `v5` | `en` | `0.7.1` | https://www.mangago.me | 18+ / NSFW |
| MangaKakalot | `en.mangakakalot` | `v7` | `en` | `0.7.1` | https://www.mangakakalove.com | Шаблон `mangabox` |
| MangaNato | `en.manganato` | `v8` | `en` | `0.7.1` | https://www.manganato.gg | Шаблон `mangabox` |
| MangaNelo | `en.manganelo` | `v4` | `en` | `0.7.1` | https://www.nelomanga.net | Шаблон `mangabox` |
| MangaPill | `en.mangapill` | `v4` | `en` | `0.7.1` | https://mangapill.com | Порт на Rust із Mihon Kotlin |
| Toonily | `en.toonily` | `v11` | `en` | `0.8.3` | https://toonily.com | Оновлений шаблон `madara` (18+) |
| Weeb Central | `en.weebcentral` | `v13` | `en` | `0.7.1` | https://weebcentral.com | Єдині обкладинки, метадані в картках, скелетон Home та ETag-оновлення |

> **Примітка для Comix:** активні дзеркала — `https://comix.li`, `https://comix.st` та `https://comix.ws` (старий `comix.to` автоматично мігрує на `comix.li`, а новий домен підтягується з `https://mycomix.info`). Перемкнути дзеркало або оновити список з хабу можна у **Comix → Settings → Connection**; пункт **Verify** потрібен лише якщо сайт сам запросив перевірку.

## Підтримка та автоматизація

Автоматичний воркфлоу ([`.github/workflows/sync-upstream.yaml`](.github/workflows/sync-upstream.yaml)) кожні 12 годин перевіряє апстрім-коміти Mihon виключно для 8 відстежуваних екстеншенів (`autoSync: true` у [`extensions.json`](extensions.json): Weeb Central, MangaFire, MangaDex, Comix, MangaDotNet, Atsumaru, Mangaball та Mangago) через [`scripts/sync-upstream.mjs`](scripts/sync-upstream.mjs), оновлює метадані й Rust-код, компілює `.aix` через `aidoku package`, перевіряє схеми й сумісність ([`scripts/build-repo.mjs`](scripts/build-repo.mjs)) та деплоїть у `gh-pages`.

```bash
# Список джерел та статус автовідстеження
node scripts/mhaid.mjs list

# Портувати або створити заготовку з Mihon (+ .cache/briefs/<id>.md)
node scripts/mhaid.mjs port <extension-name> [--lang <code>] [--watch] [--community]

# Подивитися зміни апстріму Mihon з моменту останнього коміту
node scripts/mhaid.mjs diff <id-or-name>

# Керувати списком автовідстеження
node scripts/mhaid.mjs watch <id...>
node scripts/mhaid.mjs unwatch <id...>

# Суха перевірка або запуск синку відстежуваних джерел
node scripts/mhaid.mjs sync --dry-run

# Забрати зібрані пакети з gh-pages та перевірити індекс, схеми й .aix архіви
node scripts/mhaid.mjs pull-pages
node scripts/mhaid.mjs verify
```

Щоб увімкнути ШІ-адаптацію складних змін Kotlin/JS → Rust у GitHub Actions, додайте секрет **`GEMINI_API_KEY`** у **Settings → Secrets and variables → Actions**.

## Подяки

Репозиторій спирається на відкриті розробки:

- **[Aidoku](https://github.com/Aidoku/Aidoku)** & **[aidoku-rs](https://github.com/Aidoku/aidoku-rs)** — додаток Aidoku і Rust WebAssembly SDK.
- **[Aidoku Community Sources](https://github.com/Aidoku-Community/sources)** — відкриті Rust-імплементації джерел та спільні шаблони (`mangabox`, `madara`).
- **[Keiyoushi / Mihon Extensions](https://github.com/keiyoushi/extensions-source)** — апстрім Kotlin-розширень Mihon, селектори та дзеркала.

## Застереження

Цей проєкт не має афіліації з провайдерами контенту або додатком Aidoku. Усі назви й матеріали належать їхнім правовласникам. За запитом правовласника будь-яке джерело буде видалено зі списку.
