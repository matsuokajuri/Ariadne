.. _top:

==================
Field guide
==================
---------
Subtitle
---------

:Author: A. Writer
:Version: 1.2

.. contents:: Contents

.. |logo| replace:: *the logo*
.. _site: https://example.com/a_b

First steps
===========

A paragraph with **strong**, *emphasis*, ``code *kept*``, `interpreted`,
:math:`a^2 + b^2`, a footnote [1]_, a citation [CIT2002]_, |logo| and a
link to site_ or `another one <https://example.org/>`_. See :ref:`later`.

* one
* two

  - nested

    1. deep
    2. deeper

term : classifier
    Its definition.

-o FILE     write to FILE
--verbose   say more

| Lines are
|   kept as they are

.. code-block:: python
   :caption: hello.py

   def f(x):
       return x * 2

Literal follows::

    <raw> & text

.. note:: Mind the gap.

.. warning::

   Two paragraphs.

   Really.

.. image:: missing.png
   :width: 200px
   :alt: A picture

.. _later:

Tables
======

+-----------+-----------+
| Head 1    | Head 2    |
+===========+===========+
| a         | b         |
+-----------+-----------+
| spans two             |
+-----------+-----------+

=====  =====
A      B
=====  =====
1      2
3      4
=====  =====

.. list-table:: Listed
   :header-rows: 1

   * - x
     - y
   * - 1
     - 2

.. csv-table:: Commas
   :header: "p", "q"

   "a, b", c

.. math::

   \int_0^1 x\,dx = \frac{1}{2}

.. unknown-thing:: arg

   body

>>> 1 + 1
2

.. [1] The note.
.. [CIT2002] A book.
.. A comment, not shown.
