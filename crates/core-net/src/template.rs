use std::collections::BTreeMap;

/// Replace `{{variable}}` placeholders using the active environment variables.
pub fn interpolate_vars(input: &str, vars: &BTreeMap<String, String>) -> String {
    if vars.is_empty() || !input.contains("{{") {
        return input.to_string();
    }
    let mut output = input.to_string();
    for (key, value) in vars {
        let needle = format!("{{{{{}}}}}", key);
        if output.contains(&needle) {
            output = output.replace(&needle, value);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_multiple_variables() {
        let mut vars = BTreeMap::new();
        vars.insert("host".into(), "localhost:8080".into());
        vars.insert("version".into(), "v2".into());

        let result = interpolate_vars("http://{{host}}/api/{{version}}/users", &vars);
        assert_eq!(result, "http://localhost:8080/api/v2/users");
    }
}
