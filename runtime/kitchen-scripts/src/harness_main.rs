
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("the call's folder"));
    let result = (|| -> Result<(), String> {
        let meta = std::fs::read_to_string(dir.join("meta.txt")).map_err(|e| e.to_string())?;
        let (mut inputs, mut numbers, mut texts, mut output) = (HashMap::new(), HashMap::new(), HashMap::new(), None);
        let tables = read_tables(&meta)?;
        for line in meta.lines() {
            let mut parts = line.splitn(3, ' ');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("input"), Some(name), Some(file)) => {
                    inputs.insert(name.to_string(), read_npy(&dir.join(file))?);
                }
                (Some("param"), Some(name), Some(v)) => {
                    numbers.insert(name.to_string(), v.parse::<f64>().map_err(|e| format!("{name}: {e}"))?);
                }
                (Some("text"), Some(name), Some(v)) => {
                    texts.insert(name.to_string(), v.to_string());
                }
                (Some("output"), Some(_), Some(file)) => output = Some(file.to_string()),
                _ => {}
            }
        }
        let out = user::run(&Inputs(inputs, tables), &Params { numbers, texts })?;
        out.write(&dir.join(output.ok_or("no output in meta.txt")?))
    })();
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
