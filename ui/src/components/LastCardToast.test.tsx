import { render, screen } from "@testing-library/react";
import { DMU, line, scanPrinting } from "../test/fixtures";
import LastCardToast, { lineMeta } from "./LastCardToast";

describe("LastCardToast", () => {
  it("lineMeta: set, number, variant, condition, language, foil", () => {
    expect(lineMeta(line({ printing: scanPrinting({ expansion: DMU, number: "107", variant: "borderless" }), condition: "NM", language: "IT", foil: true })))
      .toBe("DMU 107 · borderless · NM · IT · Foil");
    expect(lineMeta(line({ printing: null, condition: "NM", language: "IT" }))).toBe("NM · IT");
  });

  it("shows the last card's name with Foil and Undo", () => {
    render(<LastCardToast toast={{ state: "Added", line: line() }} onFoil={vi.fn()} onUndo={vi.fn()} onRetry={vi.fn()} />);
    expect(screen.getByRole("status")).toHaveTextContent("Counterspell");
    expect(screen.getByRole("button", { name: "Undo" })).toBeInTheDocument();
  });
});
