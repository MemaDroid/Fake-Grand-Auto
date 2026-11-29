# Необязательные ассеты FGA

Игра работает без этих файлов: для текстур и звуков используются процедурные
замены. Скачанные ассеты автоматически имеют приоритет над ними. Проверяйте
лицензию каждого файла и сохраняйте её рядом с ним.

## Текстуры

Кладните файлы в `assets/textures/`. Поддерживаются PNG и JPG; рекомендуемый
размер — 512×512 или 1024×1024. Для дорог и фасадов нужны бесшовные текстуры,
для иконок — прозрачный PNG.

| Что скачать | Путь | Подходящие источники |
| --- | --- | --- |
| Асфальт | `assets/textures/asphalt.png` | AmbientCG, Poly Haven |
| Тротуар/бетон | `assets/textures/sidewalk.png` | AmbientCG, Poly Haven |
| Кирпичный фасад | `assets/textures/brick.png` | AmbientCG, Poly Haven |
| Современный фасад | `assets/textures/modern.png` | Poly Haven |
| Фасад небоскрёба | `assets/textures/tower.png` | Poly Haven |
| Деревянный дом | `assets/textures/cabin.png` | Poly Haven |
| Окна | `assets/textures/window.png`, `window2.png` | AmbientCG, Kenney |
| Двери | `assets/textures/door.png`, `door2.png` | Kenney, AmbientCG |
| Листва | `assets/textures/foliage.png` | Poly Haven, Kenney |
| Металл | `assets/textures/metal.png` | AmbientCG |
| Трава | `assets/textures/grass.png` | Poly Haven, AmbientCG |
| Колесо | `assets/textures/wheel.png` | Kenney, OpenGameArt |
| Спортивная машина | `assets/textures/sports.png` | Kenney, OpenGameArt |
| Внедорожник | `assets/textures/suv.png` | Kenney, OpenGameArt |
| Кот | `assets/textures/cat.png` | Kenney, OpenGameArt |
| Собака | `assets/textures/dog.png` | Kenney, OpenGameArt |
| Микроволновка | `assets/textures/microwave.png` | Kenney, OpenGameArt |
| Портрет персонажа | `assets/textures/face.png` | CC0-фото, OpenGameArt |
| Свечение | `assets/textures/glow.png` | процедурный PNG |
| Тень | `assets/textures/shadow.png` | процедурный PNG |

Иконки магазинов кладутся в `assets/textures/icons/` с теми же именами, что
используются в игре:

- Оружие: `weapon_pistol`, `weapon_smg`, `weapon_shotgun`, `weapon_rifle`.
- Снаряжение: `ammo_refill`, `armor`.
- Верх: `tee_blue`, `tee_cream`, `hoodie_charcoal`, `hoodie_wine`.
- Низ: `jeans_indigo`, `jeans_black`, `cargo_olive`, `cargo_sand`.
- Головные уборы: `no_hat`, `cap_red`, `cap_navy`, `flatcap_brown`, `flatcap_gray`.
- Скины: `skin_porcelain`, `skin_peach`, `skin_tan`, `skin_umber`, `skin_ebony`.

## Звук

Кладьте OGG или MP3 в `assets/audio/`. Для эффектов рекомендуется короткий
монофайл 44,1 кГц; для радио — стерео 44,1/48 кГц. Игра сама выберет OGG раньше
MP3 и пропустит повреждённые файлы.

### Радио и меню

В каждой папке можно положить несколько треков — они будут проигрываться по
алфавиту:

- `assets/audio/radio/neon/` — Neon FM, synthwave/electronic.
- `assets/audio/radio/drive/` — Drive 104, hip-hop/trap.
- `assets/audio/radio/afterhours/` — After Hours, rock/alternative.
- `assets/audio/radio/horizon/` — Horizon Radio, chill/ambient.
- `assets/audio/menu/` — музыка главного меню.

### Эффекты

- `assets/audio/sfx/shot.ogg` — выстрел.
- `assets/audio/sfx/horn.ogg` — гудок.
- `assets/audio/sfx/explosion.ogg` — взрыв.
- `assets/audio/sfx/step.ogg` — шаг.
- `assets/audio/sfx/punch.ogg` — удар/драка.
- `assets/audio/sfx/reload.ogg` — перезарядка.
- `assets/audio/sfx/door.ogg` — дверь машины.
- `assets/audio/sfx/hit.ogg` — попадание.
- `assets/audio/sfx/pickup.ogg` — подбор предмета.

Бесплатные библиотеки: Freesound, OpenGameArt, Kenney. Для музыки используйте
треки с явной свободной лицензией и указанием автора.
