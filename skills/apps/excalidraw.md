# excalidraw

For a flowchart, a sequence or another diagram, never draw boxes by hand. Write it as Mermaid text, in one go:

    press "More tools"
    wait 500
    press "Mermaid to Excalidraw"
    wait 1500
    press ctrl+a
    type "flowchart LR\nA[Idea] --> B[Build]\nB --> C[Ship]"

- The text is always reported as UNCONFIRMED. The picture beside it shows whether it is right; then `press "Insert"`.
- Start each line of the text without spaces, because the editor adds its own.
- `LR` goes from left to right, `TD` from top to bottom, `B{Really?}` is a decision, `B -->|yes| C` puts a word on an arrow.
- It lands in the middle of the view, selected. When something is there already, first move the view with the mouse wheel, away from it: `scroll`, then insert.
- To draw freely, use the pen: `press p`.
