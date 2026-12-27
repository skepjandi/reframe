## Platforms against Linux

| | renderer | frames equal in every byte | largest difference | most pixels off by more than 8 |
|---|---|---:|---:|---:|
| ios | vello | 10 of 100 | 243 | 0.713% 09-make-it-move-vello-045.png |
| ios | tiny | 100 of 100 | 0 | 0.000%  |
| macos | vello | 10 of 100 | 243 | 0.713% 09-make-it-move-vello-045.png |
| macos | tiny | 100 of 100 | 0 | 0.000%  |
| windows | vello | 100 of 100 | 0 | 0.000%  |
| windows | tiny | 100 of 100 | 0 | 0.000%  |

## Each page on Linux

| page | renderer | order does not matter | back in time | first / each / slowest at 1080 (ms) | layout / paint (ms) | each at 2160 (ms) | against Chrome: mean off, pixels off by more than 32 | problem |
|---|---|---|---|---:|---:|---:|---:|---|
| 01-kyoto | vello | True | True | 10.28 / 6.33 / 6.92 | 0.06 / 6.27 | 25.19 | 0.94, 0.27% |  |
| 01-kyoto | tiny | True | True | 124.43 / 115.29 / 118.11 | 0.16 / 115.13 | 462.65 | 0.94, 0.27% |  |
| 02-plans | vello | True | True | 9.05 / 6.84 / 9.28 | 0.02 / 6.82 | 24.97 | 1.36, 0.55% |  |
| 02-plans | tiny | True | True | 62.72 / 56.17 / 56.67 | 0.03 / 56.14 | 231.95 | 1.34, 0.61% |  |
| 03-sales | vello | True | True | 3.3 / 1.98 / 2.11 | 0.07 / 1.95 | 8.03 | 0.17, 0.16% |  |
| 03-sales | tiny | True | True | 43.78 / 37.94 / 39.77 | 0.22 / 37.75 | 133.74 | 0.18, 0.18% |  |
| 04-quote | vello | True | True | 2.18 / 0.78 / 0.88 | 0.0 / 0.78 | 3.5 | 0.21, 0.24% |  |
| 04-quote | tiny | True | True | 15.25 / 14.08 / 21.53 | 0.02 / 14.05 | 54.13 | 0.22, 0.26% |  |
| 05-lower-third | vello | True | False | 1.67 / 0.77 / 0.99 | 0.01 / 0.75 | 4.02 | 0.10, 0.11% |  |
| 05-lower-third | tiny | True | False | 18.93 / 18.75 / 20.99 | 0.09 / 18.67 | 73.71 | 0.12, 0.14% |  |
| 06-habit | vello | True | False | 9.6 / 7.91 / 9.03 | 0.07 / 7.84 | 28.87 | 1.19, 0.50% |  |
| 06-habit | tiny | True | False | 66.37 / 64.69 / 67.05 | 0.16 / 64.52 | 250.33 | 1.16, 0.52% |  |
| 07-donut | vello | True | True | 20.09 / 18.61 / 19.14 | 0.02 / 18.59 | 52.78 | 0.77, 0.44% |  |
| 07-donut | tiny | True | True | 22.2 / 20.64 / 22.79 | 0.03 / 20.6 | 76.31 | 0.40, 0.29% |  |
| 08-recipe | vello | True | True | 4.97 / 2.79 / 2.93 | 0.01 / 2.78 | 9.48 | 1.82, 1.42% |  |
| 08-recipe | tiny | True | True | 49.2 / 46.65 / 47.14 | 0.03 / 46.62 | 176.8 | 1.85, 1.44% |  |
| 09-make-it-move | vello | True | True | 1.61 / 0.63 / 0.8 | 0.05 / 0.62 | 2.92 | 0.36, 0.45% |  |
| 09-make-it-move | tiny | True | True | 16.11 / 15.85 / 16.28 | 0.14 / 15.66 | 62.79 | 0.35, 0.44% |  |
| 10-countdown | vello | True | False | 1.93 / 0.99 / 1.27 | 0.05 / 0.94 | 3.79 | 0.20, 0.38% |  |
| 10-countdown | tiny | True | False | 15.95 / 18.37 / 19.42 | 0.16 / 18.23 | 61.18 | 0.18, 0.36% |  |
| 11-comparison | vello | True | True | 7.27 / 5.57 / 5.66 | 0.01 / 5.56 | 20.0 | 4.08, 1.53% |  |
| 11-comparison | tiny | True | True | 30.58 / 28.98 / 30.64 | 0.03 / 28.95 | 125.83 | 4.13, 1.58% |  |
| 12-chat | vello | True | False | 10.53 / 9.16 / 9.46 | 0.08 / 9.06 | 31.97 | 0.87, 0.96% |  |
| 12-chat | tiny | True | False | 81.99 / 64.37 / 76.87 | 0.2 / 64.14 | 245.67 | 0.90, 0.99% |  |
| 13-code | vello | True | True | 8.71 / 7.49 / 7.86 | 0.06 / 7.41 | 27.58 | 0.50, 0.13% |  |
| 13-code | tiny | True | True | 41.39 / 40.6 / 42.38 | 0.16 / 40.44 | 154.33 | 0.47, 0.16% |  |
| 14-jazz | vello | True | True | 10.88 / 8.82 / 9.19 | 0.01 / 8.81 | 34.17 | 1.19, 0.36% |  |
| 14-jazz | tiny | True | True | 61.44 / 59.89 / 60.6 | 0.03 / 59.85 | 236.12 | 1.22, 0.43% |  |
| 15-timeline | vello | True | True | 3.51 / 1.09 / 1.27 | 0.01 / 1.08 | 4.22 | 0.74, 0.82% |  |
| 15-timeline | tiny | True | True | 16.76 / 15.13 / 15.52 | 0.03 / 15.1 | 55.56 | 0.80, 0.90% |  |
| 16-weather | vello | True | True | 10.56 / 8.95 / 9.13 | 0.02 / 8.92 | 31.65 | 1.09, 0.28% |  |
| 16-weather | tiny | True | True | 83.89 / 79.99 / 93.54 | 0.04 / 79.95 | 327.85 | 0.95, 0.28% |  |
| 17-end-screen | vello | True | True | 7.02 / 5.46 / 6.27 | 0.01 / 5.45 | 20.82 | 0.98, 0.34% |  |
| 17-end-screen | tiny | True | True | 56.22 / 54.46 / 56.75 | 0.03 / 54.43 | 220.7 | 1.05, 0.44% |  |
| 18-statistic | vello | True | True | 2.27 / 0.93 / 1.05 | 0.04 / 0.89 | 4.03 | 1.13, 0.67% |  |
| 18-statistic | tiny | True | True | 18.14 / 16.79 / 19.63 | 0.18 / 16.6 | 66.63 | 1.13, 0.66% |  |
| 19-news-ticker | vello | True | True | 3.45 / 2.18 / 2.3 | 0.02 / 2.16 | 8.66 | 1.47, 0.84% |  |
| 19-news-ticker | tiny | True | True | 26.93 / 25.48 / 33.14 | 0.11 / 25.37 | 103.27 | 1.44, 0.84% |  |
| 20-greeting-arabic | vello | True | True | 4.02 / 2.17 / 2.26 | 0.0 / 2.17 | 9.35 | 0.61, 0.07% |  |
| 20-greeting-arabic | tiny | True | True | 45.37 / 44.04 / 46.25 | 0.02 / 44.02 | 176.02 | 0.67, 0.15% |  |

## Speed, middle of all pages (ms)

| | renderer | first | each at 1080 | slowest page at 1080 | each at 2160 |
|---|---|---:|---:|---:|---:|
| ios | vello | 8.3 | 4.8 | 17.6 | 25.2 |
| ios | tiny | 71.1 | 52.2 | 308.3 | 244.6 |
| linux | vello | 6.0 | 4.1 | 18.6 | 14.7 |
| linux | tiny | 42.6 | 39.3 | 115.3 | 144.0 |
| macos | vello | 6.6 | 3.4 | 9.2 | 12.1 |
| macos | tiny | 53.0 | 48.0 | 141.7 | 187.0 |
| windows | vello | 8.3 | 6.2 | 41.7 | 24.3 |
| windows | tiny | 49.5 | 48.2 | 143.8 | 176.8 |
