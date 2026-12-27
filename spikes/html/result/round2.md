## Platforms against Linux

| | renderer | frames equal in every byte | largest difference | most pixels off by more than 8 |
|---|---|---:|---:|---:|
| android | vello | 65 of 100 | 1 | 0.000%  |
| android | tiny | 100 of 100 | 0 | 0.000%  |
| ios | vello | 100 of 100 | 0 | 0.000%  |
| ios | tiny | 100 of 100 | 0 | 0.000%  |
| macos | vello | 100 of 100 | 0 | 0.000%  |
| macos | tiny | 100 of 100 | 0 | 0.000%  |
| windows | vello | 100 of 100 | 0 | 0.000%  |
| windows | tiny | 100 of 100 | 0 | 0.000%  |

## Each page on Linux

| page | renderer | order does not matter | back in time | first / each / slowest at 1080 (ms) | layout / paint (ms) | each at 2160 (ms) | against Chrome: mean off, pixels off by more than 32 | problem |
|---|---|---|---|---:|---:|---:|---:|---|
| 01-kyoto | vello | True | True | 11.85 / 7.7 / 8.03 | 0.07 / 7.65 | 30.55 | 0.94, 0.27% |  |
| 01-kyoto | tiny | True | True | 150.34 / 141.19 / 143.77 | 0.15 / 141.06 | 565.43 | 0.94, 0.27% |  |
| 02-plans | vello | True | True | 11.06 / 8.6 / 8.96 | 0.02 / 8.59 | 31.34 | 1.36, 0.55% |  |
| 02-plans | tiny | True | True | 73.33 / 66.51 / 69.35 | 0.03 / 66.48 | 276.47 | 1.34, 0.61% |  |
| 03-sales | vello | True | True | 3.9 / 2.62 / 2.73 | 0.08 / 2.56 | 9.02 | 0.17, 0.16% |  |
| 03-sales | tiny | True | True | 51.75 / 45.66 / 48.15 | 0.21 / 45.52 | 169.65 | 0.18, 0.18% |  |
| 04-quote | vello | True | True | 2.76 / 1.07 / 1.32 | 0.0 / 1.07 | 4.5 | 0.21, 0.24% |  |
| 04-quote | tiny | True | True | 18.71 / 16.9 / 17.66 | 0.02 / 16.88 | 70.58 | 0.22, 0.26% |  |
| 05-lower-third | vello | True | False | 2.12 / 1.01 / 1.28 | 0.02 / 0.99 | 4.38 | 0.10, 0.11% |  |
| 05-lower-third | tiny | True | False | 23.51 / 23.53 / 26.4 | 0.1 / 23.44 | 95.17 | 0.12, 0.14% |  |
| 06-habit | vello | True | False | 12.13 / 10.37 / 10.72 | 0.11 / 10.26 | 36.23 | 1.22, 0.54% |  |
| 06-habit | tiny | True | False | 86.26 / 76.61 / 79.0 | 0.15 / 76.46 | 299.99 | 1.20, 0.57% |  |
| 07-donut | vello | True | True | 24.32 / 22.76 / 24.91 | 0.02 / 22.73 | 63.7 | 0.77, 0.44% |  |
| 07-donut | tiny | True | True | 30.39 / 25.17 / 33.58 | 0.03 / 25.15 | 98.56 | 0.40, 0.29% |  |
| 08-recipe | vello | True | True | 5.9 / 3.53 / 3.66 | 0.01 / 3.52 | 10.87 | 4.71, 3.52% |  |
| 08-recipe | tiny | True | True | 58.19 / 55.34 / 56.53 | 0.03 / 55.3 | 214.23 | 4.73, 3.55% |  |
| 09-make-it-move | vello | True | True | 1.97 / 0.85 / 1.1 | 0.08 / 0.83 | 3.32 | 0.32, 0.45% |  |
| 09-make-it-move | tiny | True | True | 20.4 / 19.48 / 20.26 | 0.2 / 19.38 | 80.4 | 0.31, 0.44% |  |
| 10-countdown | vello | True | False | 2.54 / 1.38 / 1.66 | 0.07 / 1.31 | 4.61 | 0.20, 0.38% |  |
| 10-countdown | tiny | True | False | 23.5 / 22.06 / 24.83 | 0.18 / 21.87 | 82.05 | 0.18, 0.36% |  |
| 11-comparison | vello | True | True | 9.23 / 7.54 / 9.16 | 0.01 / 7.53 | 26.15 | 4.08, 1.53% |  |
| 11-comparison | tiny | True | True | 50.89 / 35.47 / 40.21 | 0.03 / 35.44 | 152.99 | 4.13, 1.58% |  |
| 12-chat | vello | True | False | 13.56 / 12.2 / 12.67 | 0.12 / 12.02 | 41.85 | 0.86, 0.96% |  |
| 12-chat | tiny | True | False | 102.24 / 76.01 / 81.87 | 0.2 / 75.79 | 293.73 | 0.89, 0.98% |  |
| 13-code | vello | True | True | 11.18 / 10.11 / 10.56 | 0.13 / 9.99 | 35.78 | 0.50, 0.13% |  |
| 13-code | tiny | True | True | 60.01 / 47.84 / 49.81 | 0.15 / 47.71 | 187.46 | 0.47, 0.16% |  |
| 14-jazz | vello | True | True | 13.06 / 10.67 / 10.95 | 0.02 / 10.66 | 40.35 | 1.19, 0.36% |  |
| 14-jazz | tiny | True | True | 75.77 / 71.5 / 74.04 | 0.03 / 71.47 | 285.09 | 1.22, 0.43% |  |
| 15-timeline | vello | True | True | 4.24 / 1.58 / 1.72 | 0.01 / 1.57 | 5.0 | 0.74, 0.82% |  |
| 15-timeline | tiny | True | True | 20.6 / 18.19 / 18.48 | 0.03 / 18.16 | 71.67 | 0.80, 0.90% |  |
| 16-weather | vello | True | True | 13.76 / 12.21 / 13.51 | 0.03 / 12.18 | 41.64 | 0.84, 0.14% |  |
| 16-weather | tiny | True | True | 116.96 / 95.32 / 98.74 | 0.04 / 95.28 | 390.97 | 0.79, 0.20% |  |
| 17-end-screen | vello | True | True | 8.64 / 6.97 / 8.98 | 0.02 / 6.96 | 26.45 | 0.98, 0.34% |  |
| 17-end-screen | tiny | True | True | 69.77 / 64.64 / 68.84 | 0.03 / 64.61 | 264.22 | 1.05, 0.44% |  |
| 18-statistic | vello | True | True | 2.73 / 1.27 / 1.35 | 0.07 / 1.2 | 4.97 | 1.13, 0.67% |  |
| 18-statistic | tiny | True | True | 22.14 / 20.34 / 21.45 | 0.19 / 20.15 | 85.46 | 1.13, 0.66% |  |
| 19-news-ticker | vello | True | True | 4.47 / 2.95 / 3.47 | 0.03 / 2.92 | 11.55 | 1.47, 0.84% |  |
| 19-news-ticker | tiny | True | True | 37.39 / 31.55 / 33.28 | 0.11 / 31.44 | 128.98 | 1.44, 0.84% |  |
| 20-greeting-arabic | vello | True | True | 4.85 / 2.68 / 3.18 | 0.01 / 2.67 | 11.28 | 0.61, 0.07% |  |
| 20-greeting-arabic | tiny | True | True | 54.45 / 52.34 / 54.77 | 0.02 / 52.31 | 212.1 | 0.67, 0.15% |  |

## Speed, middle of all pages (ms)

| | renderer | first | each at 1080 | slowest page at 1080 | each at 2160 |
|---|---|---:|---:|---:|---:|
| android | vello | 12.7 | 6.1 | 19.6 | 21.1 |
| android | tiny | 47.8 | 41.1 | 115.7 | 148.9 |
| ios | vello | 8.2 | 4.2 | 13.6 | 14.2 |
| ios | tiny | 63.6 | 47.1 | 160.4 | 199.5 |
| linux | vello | 7.3 | 5.2 | 22.8 | 18.9 |
| linux | tiny | 53.1 | 46.8 | 141.2 | 178.6 |
| macos | vello | 6.9 | 4.1 | 11.9 | 13.4 |
| macos | tiny | 56.3 | 50.7 | 147.0 | 194.6 |
| windows | vello | 10.6 | 6.8 | 40.9 | 27.9 |
| windows | tiny | 52.4 | 47.7 | 129.4 | 177.0 |
