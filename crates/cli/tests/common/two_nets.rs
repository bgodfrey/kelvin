pub fn two_nets() -> String {
    let pads: String = [(1, "A", 105, 105), (2, "A", 125, 105), (3, "B", 105, 120), (4, "B", 125, 120)]
        .iter()
        .map(|(n, net, x, y)| {
            let code = if *net == "A" { 1 } else { 2 };
            format!(
                "(footprint \"P\" (layer \"F.Cu\") (uuid \"22222222-0000-4000-8000-00000000000{n}\") (at {x} {y}) (property \"Reference\" \"U{n}\" (at 0 0 0) (layer \"F.SilkS\") (uuid \"33333333-0000-4000-8000-00000000000{n}\")) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {code} \"{net}\") (uuid \"44444444-0000-4000-8000-00000000000{n}\")))\n"
            )
        })
        .collect();
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (net 1 \"A\") (net 2 \"B\")\n(gr_rect (start 100 96) (end 140 130) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"11111111-1111-1111-1111-111111111401\"))\n{pads})\n"
    )
}
