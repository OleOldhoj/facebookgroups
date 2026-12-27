// Times in the reader's own time zone, then search, sorting and pages.
document.querySelectorAll('#logs time').forEach((t) => {
  t.textContent = new Date(t.dateTime).toLocaleString('en-GB', { dateStyle: 'medium', timeStyle: 'medium' });
});
new DataTable('#logs', {
  order: [[0, 'desc']], pageLength: 50, autoWidth: false,
  layout: { topStart: 'search', topEnd: 'pageLength', bottomStart: 'info', bottomEnd: 'paging' },
  language: { search: 'Find ', lengthMenu: '_MENU_ lines', info: '_START_ to _END_ of _TOTAL_ lines', infoFiltered: '(of _MAX_)', infoEmpty: 'No lines', zeroRecords: 'No line matches' },
});
