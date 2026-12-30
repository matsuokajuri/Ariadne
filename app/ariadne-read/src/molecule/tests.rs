use super::*;

fn atoms(name: &str, text: &str) -> usize {
    let source = Arc::new(Source::from_vec(name, text.as_bytes().to_vec()));
    let ext = name.rsplit('.').next().unwrap().to_lowercase();
    let s = open(&source, &ext).unwrap_or_else(|| panic!("{name}"));
    let s = s.unwrap_or_else(|e| panic!("{name}: {e}"));
    s.molecule().map_or(0, |m| m.molecule.atoms.len())
}

#[test]
fn every_kind() {
    let cml = r#"<?xml version="1.0"?><cml xmlns="http://www.xml-cml.org/schema"><molecule id="m"><name>water</name><atomArray>
<atom id="a1" elementType="O" x3="0" y3="0" z3="0.1"/><atom id="a2" elementType="H" x3="0.7" y3="0" z3="-0.4" formalCharge="1"/></atomArray>
<bondArray><bond atomRefs2="a1 a2" order="S"/></bondArray></molecule></cml>"#;
    let made = self::cml(cml).unwrap();
    assert!(
        made.starts_with("water\n")
            && made.contains("M  V30 2 H 0.70000 0.00000 -0.40000 0 CHG=1\n"),
        "{made}"
    );
    assert!(made.contains("M  V30 COUNTS 2 1 0 0 0\n") && made.contains("M  V30 1 1 1 2\n"));

    let dock = "REMARK  Name = x\nROOT\nATOM      1  C1  UNL     1      10.000  -2.000   3.000  1.00  0.00     0.123 A \nATOM      2  O1  UNL     1      11.200  -2.000   3.000  1.00  0.00    -0.300 OA\nENDROOT\nTORSDOF 2\n";
    let made = pdbqt(dock);
    let l: Vec<&str> = made.lines().collect();
    assert_eq!(l.len(), 3, "{made}");
    assert_eq!((&l[1][76..], &l[2][76..]), (" C", " O"));

    let made = pqr("ATOM 1 N MET 1 27.340 24.430 2.614 0.1592 1.8240\nATOM 2 CA MET A 1 26.266 25.413 2.842 0.0221 1.9080\n").unwrap();
    let l: Vec<&str> = made.lines().collect();
    assert_eq!(
        (&l[0][30..54], &l[1][21..26]),
        ("  27.340  24.430   2.614", "A   1"),
        "{made}"
    );

    let made = gaussian("%chk=a.chk\n#p B3LYP/6-31G(d) opt\n\nMethanol\n\n0 1\nC 0 0 0\n8, 1.4, 0, 0\nH(Iso=2) 0 -0.5 0.9 0.1\n\n").unwrap();
    assert_eq!(
        made,
        "3\nMethanol\nC 0.000000 0.000000 0.000000\n8 1.400000 0.000000 0.000000\nH -0.500000 0.900000 0.100000\n"
    );
    assert!(gaussian("MZ\n").is_none());

    // 食盐的原胞。
    let vasp = "NaCl\n2.82\n0 1 1\n1 0 1\n1 1 0\nNa Cl\n1 1\nSelective dynamics\nCartesian\n0 0 0 T T T\n1 1 1 F F F\n";
    let made = self::vasp(vasp).unwrap();
    assert!(
        made.contains("_cell_length_a 3.98808") && made.contains("_cell_angle_gamma 60.000000"),
        "{made}"
    );
    assert!(made.contains("Cl1 Cl 0.50000000 0.50000000 0.50000000"));

    let res = "TITL test in C2/c\nCELL 0.71073 10.0 8.0 12.0 90 100 90\nLATT 7\nSYMM -X, Y, 0.5-Z\nSFAC C O\nUNIT 8 4\nFVAR 0.5 0.7\nC1    1    0.1000    0.2000    0.3000    11.00000    0.05 =\n 0.04 0.03\nO1    2   10.50000   0.1       10.25     10.5  0.05\nQ1    1   0.1 0.1 0.1 11.0 0.05\nHKLF 4\nX1 1 0 0 0\nEND\n";
    let made = shelx(res).unwrap();
    assert!(
        made.contains("'x,-y,-0.5+z'") && made.contains("'-x+1/2,y+1/2,0.5-z+0'"),
        "{made}"
    );
    assert!(
        made.contains("O1 O 0.500000 0.100000 0.250000\n")
            && !made.contains("X1")
            && !made.contains("Q1")
    );

    for (name, text) in [
        ("a.cml", cml),
        ("a.pdbqt", dock),
        ("POSCAR.vasp", vasp),
        ("a.res", res),
        ("a.gjf", "# hf\n\nt\n\n0 1\nC 0 0 0\nO 1.2 0 0\n\n"),
    ] {
        assert!(atoms(name, text) > 1, "{name}");
    }
    assert!(is_named(Path::new("C:/x/CONTCAR")) && !is_named(Path::new("a.txt")));
}

#[test]
fn never_ends_badly() {
    for t in [
        "",
        "a\n",
        "<cml/>",
        "ATOM",
        "a\n1\n0 0 0\n0 0 0\n0 0 0\nC\n1\nD\n",
        "CELL 1 1 1 1 1 1 1\nSFAC C\nC1 0 0 0 0\n",
        "#\n\n\n\n1 1\nC\n",
        "a\n1\n1 0 0\n0 1 0\n0 0 1\nC\n9\nD\n",
    ] {
        for e in TYPES.split_whitespace() {
            let source = Arc::new(Source::from_vec(format!("a.{e}"), t.as_bytes().to_vec()));
            assert!(!matches!(open(&source, e), Some(Ok(_))), "{e}: {t}");
        }
    }
}

#[test]
fn binary_ones() {
    for (name, b) in [
        ("a.bcif", dense::tests::small_bcif()),
        ("b.mmtf", dense::tests::small_mmtf()),
    ] {
        let source = Arc::new(Source::from_vec(name, b));
        let ext = name.rsplit('.').next().unwrap();
        let s = open(&source, ext).unwrap().unwrap();
        let m = &s.molecule().unwrap().molecule;
        assert_eq!((m.atoms.len(), m.residues.len()), (5, 2), "{name}");
        assert_eq!(m.atoms[4].pos[0], 40.0);
    }
}
