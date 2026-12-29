# Security

SpaceLaunch lets an AI click and type in your apps, so we want to hear about any way around its questions.

**Report privately:** on GitHub, open the Security tab and choose "Report a vulnerability". Please do not open a public issue first.

These count as security problems:

- a risky action that runs without a question, or a question that text on screen can fake
- an action on another control, app or window than the one you approved
- a password, a password manager or an app in `never_apps` being read or used
- an API key or a screenshot going anywhere except the AI you chose
- Esc twice not stopping it

Known limits are in [Safety and limits](docs/safety.md): the risk check goes by names and is not a guarantee. Only the newest release gets fixes.
