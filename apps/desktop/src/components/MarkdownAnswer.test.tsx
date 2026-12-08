import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { MarkdownAnswer } from "./MarkdownAnswer";

describe("MarkdownAnswer", () => {
  it("renders citation markers as clickable source links", () => {
    const onCitationClick = vi.fn();
    render(
      <MarkdownAnswer onCitationClick={onCitationClick}>
        {"The document says hello [S1]."}
      </MarkdownAnswer>,
    );

    fireEvent.click(screen.getByRole("link", { name: "[S1]" }));

    expect(onCitationClick).toHaveBeenCalledWith("S1");
  });

  it("does not render raw document HTML", () => {
    const { container } = render(
      <MarkdownAnswer onCitationClick={() => undefined}>
        {'Before <img src="x" onerror="alert(1)" /> after.'}
      </MarkdownAnswer>,
    );

    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("[onerror]")).toBeNull();
  });
});
