//! What Claude asks while it works: a tool permission, questions or a plan.
use super::super::acp::redact_details;
use serde_json::{Map, Value, json};
use std::io;

pub(super) struct Interaction {
    /// Claude's own request ID; clients only see the token.
    pub(super) request_id: String,
    /// Asked by a subagent, which may outlive the turn that started it.
    pub(super) subagent: bool,
    tool: String,
    input: Value,
}

impl Interaction {
    pub(super) fn new(record: &Value) -> Option<Self> {
        let request = &record["request"];
        Some(Self {
            request_id: record["request_id"].as_str()?.to_owned(),
            subagent: request["agent_id"].is_string(),
            tool: request["tool_name"].as_str()?.to_owned(),
            input: request["input"].clone(),
        })
    }

    fn questions<'a>(&self, input: &'a Value) -> Option<&'a Vec<Value>> {
        (self.tool == "AskUserQuestion")
            .then(|| input["questions"].as_array())
            .flatten()
            .filter(|questions| !questions.is_empty())
    }

    fn plan<'a>(&self, input: &'a Value) -> Option<&'a str> {
        (self.tool == "ExitPlanMode")
            .then(|| input["plan"].as_str())
            .flatten()
    }

    pub(super) fn card(&self, token: &str, private: &[String]) -> Value {
        // Only Claude's own text is redacted: a private value such as `1` must
        // not reach the option IDs an answer is matched by.
        let mut input = self.input.clone();
        redact_details(&mut input, private);
        if let Some(questions) = self.questions(&input) {
            let questions = questions
                .iter()
                .enumerate()
                .map(|(index, question)| {
                    let options = options(question)
                        .enumerate()
                        .map(|(index, option)| {
                            let label = option["label"].as_str().unwrap_or_default();
                            let label = match option["description"].as_str() {
                                Some(text) if !text.is_empty() => format!("{label} — {text}"),
                                _ => label.to_owned(),
                            };
                            json!({"id":index.to_string(),"label":label})
                        })
                        .collect::<Vec<_>>();
                    json!({"id":index.to_string(),"prompt":question["question"],
                        "options":options,"allowMultiple":question["multiSelect"] == true})
                })
                .collect::<Vec<_>>();
            json!({"request_id":token,"kind":"question","title":"","questions":questions})
        } else if let Some(plan) = self.plan(&input) {
            json!({"request_id":token,"kind":"plan","title":"","plan":plan})
        } else {
            json!({"request_id":token,"kind":"permission","title":self.tool,"details":input})
        }
    }

    /// Claude's answer for a user's reply to the card.
    pub(super) fn answer(&self, reply: &Value) -> io::Result<Value> {
        let outcome = &reply["outcome"];
        if let Some(questions) = self.questions(&self.input) {
            return match outcome["outcome"].as_str() {
                Some("answered") => {
                    let mut input = self.input.clone();
                    input["answers"] = Value::Object(answers(questions, &outcome["answers"])?);
                    Ok(json!({"behavior":"allow","updatedInput":input}))
                }
                Some("skipped" | "cancelled") => Ok(deny("The user skipped the question.")),
                _ => Err(invalid()),
            };
        }
        let allow = if self.plan(&self.input).is_some() {
            match outcome["outcome"].as_str() {
                Some("accepted") => Some(true),
                Some("rejected" | "cancelled") => Some(false),
                _ => None,
            }
        } else {
            reply["allow"].as_bool()
        }
        .ok_or_else(invalid)?;
        Ok(if allow {
            json!({"behavior":"allow","updatedInput":self.input})
        } else {
            deny("The user denied this.")
        })
    }
}

fn options(question: &Value) -> impl Iterator<Item = &Value> {
    question["options"].as_array().into_iter().flatten()
}

/// Every question needs its own answer from the options it offered.
fn answers(questions: &[Value], replies: &Value) -> io::Result<Map<String, Value>> {
    let replies = replies.as_array().ok_or_else(invalid)?;
    if replies.len() != questions.len() {
        return Err(invalid());
    }
    let mut answers = Map::new();
    for (index, question) in questions.iter().enumerate() {
        let selected = replies
            .iter()
            .find(|reply| reply["questionId"].as_str() == Some(index.to_string().as_str()))
            .and_then(|reply| reply["selectedOptionIds"].as_array())
            .filter(|ids| ids.len() == 1 || (ids.len() > 1 && question["multiSelect"] == true))
            .ok_or_else(invalid)?;
        let labels = selected
            .iter()
            .map(|id| {
                let index = id.as_str()?.parse::<usize>().ok()?;
                options(question).nth(index)?["label"].as_str()
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(invalid)?;
        let prompt = question["question"].as_str().ok_or_else(invalid)?;
        answers.insert(prompt.to_owned(), json!(labels.join(", ")));
    }
    Ok(answers)
}

fn deny(message: &str) -> Value {
    json!({"behavior":"deny","message":message})
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "The answer does not match Claude's pending request",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(tool: &str, input: Value) -> Interaction {
        Interaction::new(&json!({"type":"control_request","request_id":"r1",
            "request":{"subtype":"can_use_tool","tool_name":tool,"input":input}}))
        .expect("request")
    }

    #[test]
    fn answers_name_the_offered_labels_and_nothing_else() {
        let asked = asked(
            "AskUserQuestion",
            json!({"questions":[
                {"question":"Format?","multiSelect":false,"options":[
                    {"label":"Short","description":"One line"},{"label":"Long"}]},
                {"question":"Parts?","multiSelect":true,"options":[
                    {"label":"Intro"},{"label":"End"}]}]}),
        );
        let card = asked.card("token", &[]);
        assert_eq!(card["kind"], "question");
        assert_eq!(
            card["questions"][0]["options"][0],
            json!({"id":"0","label":"Short — One line"})
        );
        assert_eq!(card["questions"][1]["allowMultiple"], true);
        let reply = |first: Value, second: Value| {
            json!({"outcome":{"outcome":"answered","answers":[
                {"questionId":"0","selectedOptionIds":first},
                {"questionId":"1","selectedOptionIds":second}]}})
        };
        let answer = asked
            .answer(&reply(json!(["1"]), json!(["0", "1"])))
            .expect("answered");
        assert_eq!(answer["behavior"], "allow");
        assert_eq!(
            answer["updatedInput"]["answers"],
            json!({"Format?":"Long","Parts?":"Intro, End"})
        );
        assert!(answer["updatedInput"]["questions"].is_array());
        for wrong in [
            reply(json!(["0", "1"]), json!(["0"])),
            reply(json!(["7"]), json!(["0"])),
            reply(json!([]), json!(["0"])),
            json!({"allow":true}),
        ] {
            assert!(asked.answer(&wrong).is_err(), "{wrong}");
        }
        let skipped = asked
            .answer(&json!({"outcome":{"outcome":"skipped"}}))
            .expect("skipped");
        assert_eq!(skipped["behavior"], "deny");
    }

    #[test]
    fn a_tool_or_a_plan_is_allowed_or_denied_once() {
        let tool = asked("Bash", json!({"command":"deploy --key private-value-1234"}));
        let card = tool.card("token", &["private-value-1234".into()]);
        assert_eq!(card["request_id"], "token");
        assert_eq!(card["kind"], "permission");
        assert!(!card.to_string().contains("private-value-1234"));
        let allowed = tool.answer(&json!({"allow":true})).expect("allowed");
        assert_eq!(
            allowed["updatedInput"]["command"],
            "deploy --key private-value-1234"
        );
        let denied = tool.answer(&json!({"allow":false})).expect("denied");
        assert_eq!(denied["behavior"], "deny");
        assert!(tool.answer(&json!({"choice_index":0})).is_err());

        let plan = asked("ExitPlanMode", json!({"plan":"1. Do it"}));
        assert_eq!(plan.card("token", &[])["plan"], "1. Do it");
        let accepted = plan
            .answer(&json!({"outcome":{"outcome":"accepted"}}))
            .expect("accepted");
        assert_eq!(accepted["behavior"], "allow");
    }
}
