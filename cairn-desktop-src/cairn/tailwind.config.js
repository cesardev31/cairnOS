module.exports = {
  content: ["./src/**/*.{jsx,js}"],
  theme: { extend: { containers: { sm: "480px", md: "768px", lg: "1024px", xl: "1500px" } } },
  plugins: [require("@tailwindcss/container-queries")],
};
