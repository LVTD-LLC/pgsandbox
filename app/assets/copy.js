// Copy buttons: `data-copy` names the element whose text is copied.
document.querySelectorAll("[data-copy]").forEach(function (button) {
  button.hidden = !navigator.clipboard;
  button.addEventListener("click", function () {
    var source = document.getElementById(button.dataset.copy);
    var status = button.parentElement.querySelector("[data-copy-status]");
    navigator.clipboard.writeText(source.textContent).then(
      function () { if (status) status.textContent = "Copied. Paste it into your agent."; },
      function () { if (status) status.textContent = "Copying was blocked. Select the text and copy it by hand."; }
    );
  });
});
