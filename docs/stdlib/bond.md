# Bond

A bond between two atoms, with geometry helpers.

```titrate
import tt::chem::Bond;
```

## API

| Signature | Description |
|---|---|
| `Bond.length(atoms: ArrayList<Atom>): double` | Distance between the bonded atoms. |
| `Bond.angle(other: Bond, atoms: ArrayList<Atom>): double` | Angle at the shared atom, in radians (0 if none shared). |
| `Bond.dihedral(b2: Bond, b3: Bond, atoms: ArrayList<Atom>): double` | Dihedral for the a1-a2-a3-a4 chain, in radians. |
| `Bond.isAromatic(): bool` | True when `bondType == "aromatic"`. |
| `Bond.toString(): string` | Debug string. |

The fields `atom1`, `atom2`, `bondType` and `order` are public.

## Example

```titrate
import tt::chem::Bond;
import tt::chem::Atom;
import tt::util::ArrayList;

// Bonds come from molecule builders; the helpers take an atom list.
public fn bondLength(b: Bond, atoms: ArrayList<Atom>): double {
    return b.length(atoms);
}

public fn aromatic(b: Bond): bool {
    return b.isAromatic();
}
```

## Notes

- `Bond.init` is private; bonds are created by molecule builders such as `Molecule`.
- `atom1`/`atom2` are indices into the `atoms` list passed to each method.
- `angle` returns 0.0 when the two bonds share no atom.
- `dihedral` expects `this` = a1-a2, `b2` = a2-a3 and `b3` = a3-a4; it returns 0.0 if the chain cannot be resolved.
- All angles are in radians.
