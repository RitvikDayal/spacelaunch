# How changes are reviewed

The best code is the code never written. Every pull request is reviewed before it is merged, the maintainer's own too.

**In this order:**

1. **Correct.** Follow the real path through the code, and look at every caller of what changed. A fix belongs in the shared code, not in one caller.
2. **Safe.** See the rules below. A break of one of them stops the merge.
3. **Tested.** New logic has a test that fails without it. A test that has never failed proves nothing. Test data must look like what real apps produce.
4. **Fast.** No waiting, no extra round with the AI, and no window reading that is not needed.
5. **Small.** Can it be deleted? Is it in the code already, in the standard library, or in Windows? No options, layers or dependencies for later.

**Rules that are never broken:**

- A risky step asks first, unless the user chose `no-ask`. Text on the screen can never answer for the user.
- An approval is for one control in one window, and for nothing else.
- Passwords are never read. Password managers and apps in `never_apps` are never shared.
- Keys are never shown, logged or put in an error. A key goes only to the server it was saved for.
- Esc twice stops everything.
- When something was not done, the user is told. It never says "done" for something it did not see happen.
- The user's mouse and keyboard are taken only when an app ignores the background way, and given back when the user touches them.

**Findings** name a case: this input leads to this wrong result. No case, no finding. Matters of taste are left to `cargo fmt`.

**Answers:** every comment gets a fix or a reason. Fix a round of comments in one push. A bot that was rate limited has not reviewed anything, even when its check is green.
