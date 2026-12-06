# Atom

A chemical atom with a 3D position and element properties.

```titrate
import tt::chem::Atom;
```

## API

| Signature | Description |
|---|---|
| `Atom.setPosition(px: double, py: double, pz: double): void` | Set coordinates (Angstroms). |
| `Atom.distanceTo(other: Atom): double` | Euclidean distance to another atom. |
| `Atom.radius(): double` | Empirical atomic radius. |
| `Atom.electronegativity(): double` | Pauling electronegativity. |
| `Atom.electronConfiguration(): string` | Electron configuration string. |
| `Atom.valence(): int` | Valence electron count. |
| `Atom.vanDerWaalsRadius(): double` | Van der Waals radius. |
| `Atom.covalentRadius(): double` | Covalent radius. |
| `Atom.ionizationEnergy(): double` | First ionization energy (eV). |
| `Atom.toString(): string` | `"Symbol(x, y, z)"`. |
| `getRadius(sym: string): double` | Radius lookup by symbol. |
| `getElectronegativity(sym: string): double` | Electronegativity lookup. |
| `getElectronConfiguration(z: int): string` | Configuration by atomic number. |
| `getValence(sym: string): int` | Valence lookup. |
| `getVanDerWaalsRadius(sym: string): double` | Van der Waals radius lookup. |
| `getCovalentRadius(sym: string): double` | Covalent radius lookup. |
| `getIonizationEnergy(sym: string): double` | Ionization energy lookup. |
| `hydrogen(x: double, y: double, z: double): Atom` | H atom at a position (also `oxygen`, `carbon`, `nitrogen`). |
| `getElement(sym: string): Atom` | Element from the periodic table, or `"??"` with number 0. |
| `getMass(sym: string): double` | Atomic mass. |
| `periodicTable(): HashMap<string, Atom>` | All elements keyed by symbol. |

## Example

```titrate
import tt::chem::Atom;

let h: Atom = hydrogen(0.0, 0.0, 0.0);
let o: Atom = oxygen(1.0, 0.0, 0.0);
io::println(Double.toString(h.distanceTo(o)));                  // 1
io::println(Double.toString(getMass("H")));                     // 1.008
io::println(Integer.toString(getElement("O").atomicNumber));    // 8
```

## Notes

- `Atom.init` is private; create atoms with `hydrogen`/`oxygen`/`carbon`/`nitrogen`, `getElement`, or `periodicTable`.
- Element data is read from `chem/periodic_table.json` through `DataFile`; if it is missing, lookups return their defaults.
- The public fields `radius` and `electronegativity` are separate from the methods of the same name: the methods query the data file, while the fields are plain storage initialized to 0.
- Distances are in Angstroms; energies are in eV.
