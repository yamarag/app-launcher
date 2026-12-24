import { render, screen } from "@testing-library/react";
import App from "./App";

test("the window shows the list", () => {
  render(<App />);
  expect(screen.getByRole("main")).toBeInTheDocument();
});
