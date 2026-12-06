# Alignment

Pairwise sequence alignment: global Needleman-Wunsch and local Smith-Waterman.

```titrate
import tt::bio::Alignment;
```

## API

| Signature | Description |
|---|---|
| `AlignmentResult.init(seq1Aligned: string, seq2Aligned: string, score: int, identity: double)` | Result record; all fields are public. |
| `needlemanWunsch(seq1: string, seq2: string, gapPenalty: int): AlignmentResult` | Global alignment. |
| `smithWaterman(seq1: string, seq2: string, gapPenalty: int): AlignmentResult` | Local alignment. |
| `smithWatermanAffine(seq1: string, seq2: string, matchScore: int, mismatchPenalty: int, gapOpen: int, gapExtend: int): AlignmentResult` | Local alignment with affine gap costs. |

## Example

```titrate
import tt::bio::Alignment;

let r: AlignmentResult = needlemanWunsch("GATTACA", "GCATGCU", -1);
io::println(r.seq1Aligned);
io::println(r.seq2Aligned);
io::println(Integer.toString(r.score));
io::println(Double.toString(r.identity));
```

## Notes

- Residue scores come from BLOSUM62 (`bio/scoring_matrices.json`); an unknown pair scores 0.
- `gapPenalty` is normally negative.
- `identity` is matching columns divided by aligned columns (0.0 when the alignment is empty).
- Time and memory are O(m*n) in the sequence lengths.
- The affine variant uses `matchScore`/`mismatchPenalty` instead of the substitution matrix.
- `AlignmentResult` fields: `seq1Aligned`, `seq2Aligned`, `score`, `identity`.
