# Workload classifier metrics

**Synthetic evaluation only.** The dataset is generated from
hand-written distributions; these numbers validate the pipeline, not
real-world accuracy.

- accuracy: 0.7358
- train samples: 1890
- test samples: 810

## Confusion matrix (rows = true, columns = predicted)

| true \ pred | background | browsing | development | gaming | idle | media | meeting | mixed | office |
|---|---|---|---|---|---|---|---|---|---|
| background | 84 | 0 | 1 | 0 | 0 | 3 | 0 | 0 | 2 |
| browsing | 2 | 45 | 0 | 0 | 0 | 16 | 21 | 1 | 5 |
| development | 1 | 0 | 73 | 1 | 0 | 3 | 0 | 12 | 0 |
| gaming | 0 | 0 | 1 | 89 | 0 | 0 | 0 | 0 | 0 |
| idle | 0 | 0 | 0 | 0 | 90 | 0 | 0 | 0 | 0 |
| media | 8 | 8 | 1 | 0 | 0 | 56 | 3 | 10 | 4 |
| meeting | 1 | 12 | 0 | 0 | 0 | 1 | 64 | 6 | 6 |
| mixed | 3 | 1 | 30 | 1 | 0 | 13 | 8 | 34 | 0 |
| office | 3 | 7 | 0 | 0 | 13 | 4 | 2 | 0 | 61 |
